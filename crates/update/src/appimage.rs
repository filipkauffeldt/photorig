use std::fs::File;
use std::path::Path;

use tempfile::NamedTempFile;

use crate::UpdateError;
use crate::install::{folder_write_failure, parent_folder};
use crate::staging::{STAGING_PREFIX, remove_stale_staging_entries_in};

pub(crate) fn replace_appimage_file(
    new_appimage: &Path,
    installed: &Path,
) -> Result<(), UpdateError> {
    let folder = parent_folder(installed)?;
    remove_stale_staging_entries_in(folder);
    let permissions = std::fs::metadata(installed)
        .map_err(|error| folder_write_failure(error, folder))?
        .permissions();
    let staged = copy_into_hidden_file_in(new_appimage, folder)?;
    std::fs::set_permissions(staged.path(), permissions)
        .map_err(|error| folder_write_failure(error, folder))?;
    staged
        .persist(installed)
        .map_err(|error| folder_write_failure(error.error, folder))?;
    Ok(())
}

fn copy_into_hidden_file_in(source: &Path, folder: &Path) -> Result<NamedTempFile, UpdateError> {
    let write_failure = |error| folder_write_failure(error, folder);
    let mut staged = tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .tempfile_in(folder)
        .map_err(write_failure)?;
    let mut source_file = File::open(source).map_err(write_failure)?;
    std::io::copy(&mut source_file, staged.as_file_mut()).map_err(write_failure)?;
    staged.as_file().sync_all().map_err(write_failure)?;
    Ok(staged)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct Install {
        _root: tempfile::TempDir,
        folder: std::path::PathBuf,
        appimage: std::path::PathBuf,
        new_appimage: std::path::PathBuf,
    }

    fn installed_appimage() -> Install {
        let root = tempfile::tempdir().expect("temp dir");
        let folder = root.path().join("Apps");
        std::fs::create_dir(&folder).expect("create the install folder");
        let appimage = folder.join("PhotoRig.AppImage");
        std::fs::write(&appimage, b"old").expect("write the old AppImage");
        std::fs::set_permissions(&appimage, std::fs::Permissions::from_mode(0o750))
            .expect("make it executable");
        let new_appimage = root.path().join("download.AppImage");
        std::fs::write(&new_appimage, b"new").expect("write the download");
        Install {
            _root: root,
            folder,
            appimage,
            new_appimage,
        }
    }

    fn folder_entries(folder: &Path) -> Vec<String> {
        std::fs::read_dir(folder)
            .expect("list the folder")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    #[test]
    fn replaces_the_appimage_and_keeps_its_permissions() {
        let install = installed_appimage();

        replace_appimage_file(&install.new_appimage, &install.appimage).expect("replaced");

        assert_eq!(std::fs::read(&install.appimage).expect("read"), b"new");
        let mode = std::fs::metadata(&install.appimage)
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o750);
        assert_eq!(folder_entries(&install.folder), ["PhotoRig.AppImage"]);
    }

    #[test]
    fn staging_left_by_a_crashed_update_is_removed_before_the_next_one() {
        let install = installed_appimage();
        let crashed_copy = install.folder.join(".photorig-update-Crashed");
        std::fs::write(&crashed_copy, b"half of an AppImage").expect("write the leftover");

        replace_appimage_file(&install.new_appimage, &install.appimage).expect("replaced");

        assert_eq!(folder_entries(&install.folder), ["PhotoRig.AppImage"]);
    }

    #[test]
    fn a_read_only_folder_is_reported_and_the_old_appimage_stays() {
        let install = installed_appimage();
        std::fs::set_permissions(&install.folder, std::fs::Permissions::from_mode(0o555))
            .expect("make the folder read-only");

        let result = replace_appimage_file(&install.new_appimage, &install.appimage);

        std::fs::set_permissions(&install.folder, std::fs::Permissions::from_mode(0o755))
            .expect("make the folder writable again");
        assert!(matches!(
            result,
            Err(UpdateError::InstallFolderNotWritable { .. })
        ));
        assert_eq!(std::fs::read(&install.appimage).expect("read"), b"old");
    }
}
