use std::fs::DirEntry;
use std::path::Path;

pub(crate) const STAGING_PREFIX: &str = ".photorig-update-";

pub(crate) fn remove_stale_staging_entries_in(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    entries
        .filter_map(Result::ok)
        .filter(is_staging_entry)
        .for_each(|entry| remove_entry_without_following_links(&entry));
}

fn is_staging_entry(entry: &DirEntry) -> bool {
    entry
        .file_name()
        .to_str()
        .is_some_and(|name| name.starts_with(STAGING_PREFIX))
}

fn remove_entry_without_following_links(entry: &DirEntry) {
    let is_real_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
    let _ = match is_real_folder {
        true => std::fs::remove_dir_all(entry.path()),
        false => std::fs::remove_file(entry.path()),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_entries(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .expect("list the folder")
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

    #[test]
    fn removes_leftover_staging_files_and_folders() {
        let folder = tempfile::tempdir().expect("temp dir");
        std::fs::write(folder.path().join(".photorig-update-AbC123"), b"half copy")
            .expect("write a staged file");
        let staged_bundle = folder.path().join(".photorig-update-XyZ789/unpacked");
        std::fs::create_dir_all(staged_bundle.join("PhotoRig.app/Contents")).expect("create");
        std::fs::write(
            staged_bundle.join("PhotoRig.app/Contents/Info.plist"),
            b"<plist/>",
        )
        .expect("write");

        remove_stale_staging_entries_in(folder.path());

        assert!(folder_entries(folder.path()).is_empty());
    }

    #[test]
    fn leaves_everything_that_is_not_staging_alone() {
        let folder = tempfile::tempdir().expect("temp dir");
        std::fs::write(folder.path().join("PhotoRig.AppImage"), b"app").expect("write");
        std::fs::write(folder.path().join(".photorig-settings"), b"settings").expect("write");
        std::fs::write(folder.path().join("photorig-update-notes.txt"), b"notes").expect("write");
        std::fs::create_dir(folder.path().join("Documents")).expect("create");
        std::fs::write(folder.path().join(".photorig-update-stale"), b"stale").expect("write");

        remove_stale_staging_entries_in(folder.path());

        assert_eq!(
            folder_entries(folder.path()),
            [
                ".photorig-settings",
                "Documents",
                "PhotoRig.AppImage",
                "photorig-update-notes.txt"
            ]
        );
    }

    #[test]
    fn a_missing_folder_is_ignored() {
        let root = tempfile::tempdir().expect("temp dir");

        remove_stale_staging_entries_in(&root.path().join("gone"));

        assert!(folder_entries(root.path()).is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn a_staging_link_is_removed_without_touching_its_target() {
        let root = tempfile::tempdir().expect("temp dir");
        let target = root.path().join("precious");
        std::fs::create_dir(&target).expect("create the target");
        std::fs::write(target.join("photo.nef"), b"photo").expect("write");
        let folder = root.path().join("Apps");
        std::fs::create_dir(&folder).expect("create the folder");
        std::os::unix::fs::symlink(&target, folder.join(".photorig-update-link")).expect("link");

        remove_stale_staging_entries_in(&folder);

        assert!(folder_entries(&folder).is_empty());
        assert_eq!(
            std::fs::read(target.join("photo.nef")).expect("read"),
            b"photo"
        );
    }
}
