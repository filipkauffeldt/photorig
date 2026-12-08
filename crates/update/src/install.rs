use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::UpdateError;
use crate::appimage::replace_appimage_file;
use crate::disk_image::save_and_open_disk_image;
use crate::download::DownloadedUpdate;
use crate::install_kind::InstallStep;
use crate::mac_app::replace_app_bundle;
use crate::rpm::install_rpm_with_package_manager;
use crate::windows_installer::start_windows_installer;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    ReadyToRelaunch(Relaunch),
    DiskImageOpened { path: PathBuf },
    InstallerStarted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relaunch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
}

pub fn install_update(downloaded: DownloadedUpdate) -> Result<InstallOutcome, UpdateError> {
    let DownloadedUpdate { package, file, .. } = downloaded;
    match package.step {
        InstallStep::ReplaceMacApp { bundle } => {
            replace_app_bundle(file.path(), &bundle)?;
            Ok(relaunch_with_open(&bundle))
        }
        InstallStep::OpenDiskImage => {
            let path = save_and_open_disk_image(file.path(), &package.link.url)?;
            Ok(InstallOutcome::DiskImageOpened { path })
        }
        InstallStep::RunWindowsInstaller => {
            start_windows_installer(file)?;
            Ok(InstallOutcome::InstallerStarted)
        }
        InstallStep::ReplaceAppImage { file: appimage } => {
            replace_appimage_file(file.path(), &appimage)?;
            Ok(relaunch_directly(appimage))
        }
        InstallStep::InstallRpm { executable } => {
            install_rpm_with_package_manager(file.path())?;
            Ok(relaunch_directly(executable))
        }
    }
}

pub fn start_installed_version(relaunch: &Relaunch) -> Result<(), UpdateError> {
    Command::new(&relaunch.program)
        .args(&relaunch.arguments)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("ARGV0")
        .env_remove("OWD")
        .spawn()
        .map(drop)
        .map_err(UpdateError::RelaunchFailed)
}

fn relaunch_with_open(bundle: &Path) -> InstallOutcome {
    InstallOutcome::ReadyToRelaunch(Relaunch {
        program: PathBuf::from("open"),
        arguments: vec![OsString::from("-n"), bundle.as_os_str().to_owned()],
    })
}

fn relaunch_directly(program: PathBuf) -> InstallOutcome {
    InstallOutcome::ReadyToRelaunch(Relaunch {
        program,
        arguments: Vec::new(),
    })
}

pub(crate) fn install_failure(error: impl std::fmt::Display) -> UpdateError {
    UpdateError::InstallFailed {
        message: error.to_string(),
    }
}

pub(crate) fn folder_write_failure(error: std::io::Error, folder: &Path) -> UpdateError {
    match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            UpdateError::InstallFolderNotWritable {
                folder: folder.to_path_buf(),
            }
        }
        _ => install_failure(error),
    }
}

pub(crate) fn parent_folder(path: &Path) -> Result<&Path, UpdateError> {
    path.parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .ok_or_else(|| install_failure(format!("{} has no folder", path.display())))
}
