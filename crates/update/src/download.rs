use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::Sender;

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::UpdateError;
use crate::check::{AvailableUpdate, Package};
use crate::feed::UpdateFeed;
use crate::http::{OpenDownload, download_read_failure, open_download};
use crate::install_kind::InstallStep;
use crate::manifest::ExpectedContents;
use crate::signature::{PackageSignature, ReleaseKey, SignatureCheck};

const CHUNK_SIZE: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DownloadProgress {
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
}

#[derive(Debug)]
pub struct DownloadedUpdate {
    pub version: String,
    pub(crate) package: Package,
    pub(crate) file: NamedTempFile,
}

impl DownloadedUpdate {
    pub fn path(&self) -> &Path {
        self.file.path()
    }
}

pub fn download_update(
    feed: &UpdateFeed,
    update: &AvailableUpdate,
    progress: &Sender<DownloadProgress>,
) -> Result<DownloadedUpdate, UpdateError> {
    download_package(feed, &update.version, &update.package, progress)
}

pub fn download_disk_image_fallback(
    feed: &UpdateFeed,
    update: &AvailableUpdate,
    progress: &Sender<DownloadProgress>,
) -> Result<DownloadedUpdate, UpdateError> {
    let Some(disk_image) = &update.disk_image_fallback else {
        return Err(UpdateError::NoDiskImage);
    };
    download_package(feed, &update.version, disk_image, progress)
}

fn download_package(
    feed: &UpdateFeed,
    version: &str,
    package: &Package,
    progress: &Sender<DownloadProgress>,
) -> Result<DownloadedUpdate, UpdateError> {
    let signature = PackageSignature::decode(&package.link.signature)?;
    let expected = package.link.expected.as_ref();
    let mut download = open_download(&package.link.url).map_err(|error| match error {
        UpdateError::UnexpectedStatus { status: 404 } if expected.is_some() => {
            UpdateError::DevBuildGone
        }
        other => other,
    })?;
    let mut file = create_download_file(&package.step)?;
    copy_while_verifying(
        &mut download,
        file.as_file_mut(),
        feed.release_key(),
        &signature,
        expected,
        progress,
    )?;
    Ok(DownloadedUpdate {
        version: version.to_owned(),
        package: package.clone(),
        file,
    })
}

fn create_download_file(step: &InstallStep) -> Result<NamedTempFile, UpdateError> {
    tempfile::Builder::new()
        .prefix("photorig-update-")
        .suffix(package_file_suffix(step))
        .tempfile()
        .map_err(UpdateError::DownloadNotSaved)
}

fn package_file_suffix(step: &InstallStep) -> &'static str {
    match step {
        InstallStep::ReplaceMacApp { .. } => ".app.tar.gz",
        InstallStep::OpenDiskImage => ".dmg",
        InstallStep::RunWindowsInstaller => ".exe",
        InstallStep::ReplaceAppImage { .. } => ".AppImage",
        InstallStep::InstallRpm { .. } => ".rpm",
    }
}

fn copy_while_verifying(
    download: &mut OpenDownload,
    file: &mut File,
    key: &ReleaseKey,
    signature: &PackageSignature,
    expected: Option<&ExpectedContents>,
    progress: &Sender<DownloadProgress>,
) -> Result<(), UpdateError> {
    let mut check = SignatureCheck::start(key, signature)?;
    let mut contents = Sha256::new();
    let mut buffer = vec![0; CHUNK_SIZE];
    let mut received_bytes = 0;
    report_progress(progress, received_bytes, download.total_bytes);
    loop {
        let read = download
            .body
            .read(&mut buffer)
            .map_err(download_read_failure)?;
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read];
        check.add(chunk);
        contents.update(chunk);
        file.write_all(chunk)
            .map_err(UpdateError::DownloadNotSaved)?;
        received_bytes += read as u64;
        if expected.is_some_and(|expected| received_bytes > expected.size) {
            return Err(UpdateError::SignatureMismatch);
        }
        report_progress(progress, received_bytes, download.total_bytes);
    }
    file.flush().map_err(UpdateError::DownloadNotSaved)?;
    if expected.is_some_and(|expected| !holds_what_is_expected(received_bytes, contents, expected))
    {
        return Err(UpdateError::SignatureMismatch);
    }
    check.finish()
}

fn holds_what_is_expected(size: u64, contents: Sha256, expected: &ExpectedContents) -> bool {
    let sha256: String = contents
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    size == expected.size && sha256.eq_ignore_ascii_case(&expected.sha256)
}

fn report_progress(
    progress: &Sender<DownloadProgress>,
    received_bytes: u64,
    total_bytes: Option<u64>,
) {
    let _ = progress.send(DownloadProgress {
        received_bytes,
        total_bytes,
    });
}
