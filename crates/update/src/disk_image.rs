use std::path::{Path, PathBuf};
use std::process::Command;

use crate::UpdateError;

const FALLBACK_FILE_NAME: &str = "PhotoRig.dmg";

pub(crate) fn save_and_open_disk_image(
    downloaded_file: &Path,
    package_url: &str,
) -> Result<PathBuf, UpdateError> {
    let downloads = dirs::download_dir().ok_or(UpdateError::DownloadsFolderUnknown)?;
    let saved = save_in_folder(downloaded_file, &file_name_in_url(package_url), &downloads)?;
    open_with_default_app(&saved)?;
    Ok(saved)
}

pub(crate) fn save_in_folder(
    downloaded_file: &Path,
    file_name: &str,
    folder: &Path,
) -> Result<PathBuf, UpdateError> {
    std::fs::create_dir_all(folder).map_err(UpdateError::DownloadNotSaved)?;
    let target = first_free_path(folder, file_name);
    if let Err(error) = std::fs::copy(downloaded_file, &target) {
        let _ = std::fs::remove_file(&target);
        return Err(UpdateError::DownloadNotSaved(error));
    }
    Ok(target)
}

pub(crate) fn file_name_in_url(url: &str) -> String {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    let last_segment = without_query.rsplit('/').next().unwrap_or_default();
    match Path::new(last_segment).file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => FALLBACK_FILE_NAME.to_owned(),
    }
}

fn first_free_path(folder: &Path, file_name: &str) -> PathBuf {
    let name = Path::new(file_name);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    (0..)
        .map(|copy| match copy {
            0 => folder.join(file_name),
            copy => folder.join(format!("{stem} ({copy}){extension}")),
        })
        .find(|candidate| !candidate.exists())
        .expect("an unbounded range always yields a free name")
}

fn open_with_default_app(path: &Path) -> Result<(), UpdateError> {
    let opened = Command::new("open")
        .arg(path)
        .status()
        .is_ok_and(|status| status.success());
    match opened {
        true => Ok(()),
        false => Err(UpdateError::DiskImageNotOpened {
            path: path.to_path_buf(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_file_is_named_after_the_release_file() {
        assert_eq!(
            file_name_in_url(
                "https://github.com/o/r/releases/download/v0.2.0/photorig-0.2.0-mac-arm64.dmg"
            ),
            "photorig-0.2.0-mac-arm64.dmg"
        );
        assert_eq!(
            file_name_in_url("https://example.com/a/photorig.dmg?token=1"),
            "photorig.dmg"
        );
        assert_eq!(file_name_in_url("https://example.com/"), FALLBACK_FILE_NAME);
        assert_eq!(
            file_name_in_url("https://example.com/.."),
            FALLBACK_FILE_NAME
        );
    }

    #[test]
    fn an_existing_download_is_never_overwritten() {
        let folder = tempfile::tempdir().expect("temp dir");
        let source = folder.path().join("source.bin");
        std::fs::write(&source, b"new").expect("write source");
        let downloads = folder.path().join("Downloads");
        std::fs::create_dir(&downloads).expect("create downloads");
        std::fs::write(downloads.join("photorig.dmg"), b"old").expect("write existing");

        let saved = save_in_folder(&source, "photorig.dmg", &downloads).expect("save works");

        assert_eq!(saved, downloads.join("photorig (1).dmg"));
        assert_eq!(
            std::fs::read(downloads.join("photorig.dmg")).expect("read"),
            b"old"
        );
        assert_eq!(std::fs::read(&saved).expect("read"), b"new");
    }
}
