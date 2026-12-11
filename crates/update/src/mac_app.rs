use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use flate2::read::GzDecoder;
use tempfile::TempDir;

use crate::UpdateError;
use crate::install::{folder_write_failure, install_failure, parent_folder};
use crate::staging::{STAGING_PREFIX, remove_stale_staging_entries_in};

const UNPACKED_FOLDER: &str = "unpacked";
const PREVIOUS_BUNDLE: &str = "previous.app";

pub(crate) fn replace_app_bundle(archive: &Path, bundle: &Path) -> Result<(), UpdateError> {
    let folder = parent_folder(bundle)?;
    remove_stale_staging_entries_in(folder);
    let staging = create_staging_folder_beside(folder)?;
    let new_bundle = unpack_app_archive(archive, staging.path())?;
    let previous_bundle = staging.path().join(PREVIOUS_BUNDLE);
    std::fs::rename(bundle, &previous_bundle)
        .map_err(|error| folder_write_failure(error, folder))?;
    move_new_bundle_in_or_restore_previous(&new_bundle, bundle, &previous_bundle)?;
    mark_bundle_changed(bundle);
    Ok(())
}

fn create_staging_folder_beside(folder: &Path) -> Result<TempDir, UpdateError> {
    tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .tempdir_in(folder)
        .map_err(|error| folder_write_failure(error, folder))
}

fn unpack_app_archive(archive: &Path, staging: &Path) -> Result<PathBuf, UpdateError> {
    let unpacked = staging.join(UNPACKED_FOLDER);
    let compressed = File::open(archive).map_err(install_failure)?;
    tar::Archive::new(GzDecoder::new(BufReader::new(compressed)))
        .unpack(&unpacked)
        .map_err(|error| install_failure(format!("can't unpack the update: {error}")))?;
    single_app_bundle_in(&unpacked)
}

fn single_app_bundle_in(folder: &Path) -> Result<PathBuf, UpdateError> {
    let bundles: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(install_failure)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_dir() && path.extension().is_some_and(|extension| extension == "app")
        })
        .collect();
    match <[PathBuf; 1]>::try_from(bundles) {
        Ok([bundle]) => Ok(bundle),
        Err(_) => Err(install_failure(
            "the update archive doesn't hold exactly one app",
        )),
    }
}

fn move_new_bundle_in_or_restore_previous(
    new_bundle: &Path,
    bundle: &Path,
    previous_bundle: &Path,
) -> Result<(), UpdateError> {
    let folder = parent_folder(bundle)?;
    let Err(move_error) = std::fs::rename(new_bundle, bundle) else {
        return Ok(());
    };
    std::fs::rename(previous_bundle, bundle).map_err(|restore_error| {
        install_failure(format!(
            "the new app couldn't be moved in ({move_error}) and the old one couldn't be put back ({restore_error})"
        ))
    })?;
    Err(folder_write_failure(move_error, folder))
}

// LaunchServices reads a bundle's Info.plist again only when the bundle's modification time moves.
fn mark_bundle_changed(bundle: &Path) {
    let _ = File::open(bundle).and_then(|folder| folder.set_modified(SystemTime::now()));
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    struct Applications {
        root: TempDir,
        bundle: PathBuf,
    }

    impl Applications {
        fn folder(&self) -> PathBuf {
            self.root.path().join("Applications")
        }

        fn entries(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.folder())
                .expect("list Applications")
                .map(|entry| {
                    entry
                        .expect("entry")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            names.sort();
            names
        }

        fn bundle_file(&self, relative: &str) -> Vec<u8> {
            std::fs::read(self.bundle.join(relative)).expect("read a bundle file")
        }
    }

    fn installed_old_version() -> Applications {
        let root = tempfile::tempdir().expect("temp dir");
        let bundle = root.path().join("Applications/PhotoRig.app");
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).expect("create the bundle");
        std::fs::write(bundle.join("Contents/MacOS/photorig"), b"old binary").expect("write");
        std::fs::write(bundle.join("Contents/Old.txt"), b"only in the old version").expect("write");
        Applications { root, bundle }
    }

    fn app_archive(root: &Path, top_level: &str) -> PathBuf {
        let archive_path = root.join("photorig.app.tar.gz");
        let encoder = GzEncoder::new(
            File::create(&archive_path).expect("create the archive"),
            Compression::fast(),
        );
        let mut builder = tar::Builder::new(encoder);
        append_file(
            &mut builder,
            &format!("{top_level}/Contents/MacOS/photorig"),
            b"new binary",
            0o755,
        );
        append_file(
            &mut builder,
            &format!("{top_level}/Contents/Info.plist"),
            b"<plist/>",
            0o644,
        );
        builder
            .into_inner()
            .expect("finish the tar")
            .finish()
            .expect("finish the gzip");
        archive_path
    }

    fn append_file(
        builder: &mut tar::Builder<GzEncoder<File>>,
        path: &str,
        contents: &[u8],
        mode: u32,
    ) {
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder
            .append_data(&mut header, path, contents)
            .expect("append to the tar");
    }

    #[test]
    fn the_new_bundle_replaces_the_old_one_completely() {
        let applications = installed_old_version();
        let archive = app_archive(applications.root.path(), "PhotoRig.app");

        replace_app_bundle(&archive, &applications.bundle).expect("the bundle is replaced");

        assert_eq!(
            applications.bundle_file("Contents/MacOS/photorig"),
            b"new binary"
        );
        assert!(!applications.bundle.join("Contents/Old.txt").exists());
        let mode = std::fs::metadata(applications.bundle.join("Contents/MacOS/photorig"))
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
        assert_eq!(applications.entries(), ["PhotoRig.app"]);
    }

    #[test]
    fn staging_left_by_a_crashed_update_is_removed_before_the_next_one() {
        let applications = installed_old_version();
        let crashed_unpack = applications
            .folder()
            .join(".photorig-update-Crashed/unpacked/PhotoRig.app/Contents");
        std::fs::create_dir_all(&crashed_unpack).expect("create the leftover");
        let archive = app_archive(applications.root.path(), "PhotoRig.app");

        replace_app_bundle(&archive, &applications.bundle).expect("the bundle is replaced");

        assert_eq!(applications.entries(), ["PhotoRig.app"]);
    }

    #[test]
    fn a_bundle_renamed_in_the_archive_still_lands_at_the_installed_path() {
        let applications = installed_old_version();
        let archive = app_archive(applications.root.path(), "photorig.app");

        replace_app_bundle(&archive, &applications.bundle).expect("the bundle is replaced");

        assert_eq!(
            applications.bundle_file("Contents/MacOS/photorig"),
            b"new binary"
        );
        assert_eq!(applications.entries(), ["PhotoRig.app"]);
    }

    #[test]
    fn a_read_only_applications_folder_asks_for_the_disk_image() {
        let applications = installed_old_version();
        let archive = app_archive(applications.root.path(), "PhotoRig.app");
        std::fs::set_permissions(
            applications.folder(),
            std::fs::Permissions::from_mode(0o555),
        )
        .expect("make Applications read-only");

        let result = replace_app_bundle(&archive, &applications.bundle);

        std::fs::set_permissions(
            applications.folder(),
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("make Applications writable again");
        assert!(matches!(
            result,
            Err(UpdateError::InstallFolderNotWritable { .. })
        ));
        assert_eq!(
            applications.bundle_file("Contents/MacOS/photorig"),
            b"old binary"
        );
    }

    #[test]
    fn an_archive_without_an_app_leaves_the_old_bundle_alone() {
        let applications = installed_old_version();
        let archive = app_archive(applications.root.path(), "Something");

        let result = replace_app_bundle(&archive, &applications.bundle);

        assert!(matches!(result, Err(UpdateError::InstallFailed { .. })));
        assert_eq!(
            applications.bundle_file("Contents/MacOS/photorig"),
            b"old binary"
        );
        assert_eq!(applications.entries(), ["PhotoRig.app"]);
    }

    #[test]
    fn a_failed_move_puts_the_previous_bundle_back() {
        let applications = installed_old_version();
        let staging = applications.root.path().join("staging");
        std::fs::create_dir(&staging).expect("create staging");
        let previous = staging.join(PREVIOUS_BUNDLE);
        std::fs::rename(&applications.bundle, &previous).expect("move the old bundle aside");

        let result = move_new_bundle_in_or_restore_previous(
            &staging.join("missing.app"),
            &applications.bundle,
            &previous,
        );

        assert!(matches!(result, Err(UpdateError::InstallFailed { .. })));
        assert_eq!(
            applications.bundle_file("Contents/MacOS/photorig"),
            b"old binary"
        );
    }
}
