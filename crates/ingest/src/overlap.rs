use std::path::Path;

use crate::session::resolved_path;

/// Whether one of two folders lies in the other, however either is spelled or linked.
pub fn folders_overlap(first: &Path, second: &Path) -> bool {
    let [first, second] =
        [first, second].map(|folder| resolved_path(folder).unwrap_or_else(|_| folder.to_owned()));
    lies_in(&first, &second) || lies_in(&second, &first)
}

fn lies_in(inner: &Path, outer: &Path) -> bool {
    inner
        .ancestors()
        .any(|ancestor| is_spelled_alike(ancestor, outer) || is_same_directory(ancestor, outer))
}

// NTFS and APFS take names that differ only in case for one; elsewhere they are two.
fn is_spelled_alike(first: &Path, second: &Path) -> bool {
    match cfg!(any(windows, target_os = "macos")) {
        true => first.to_string_lossy().to_lowercase() == second.to_string_lossy().to_lowercase(),
        false => first == second,
    }
}

// Catches one folder mounted at two places, which no spelling shows.
#[cfg(unix)]
fn is_same_directory(first: &Path, second: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let identity = |folder: &Path| {
        let metadata = std::fs::metadata(folder).ok()?;
        Some((metadata.dev(), metadata.ino()))
    };
    identity(first).is_some_and(|first| identity(second) == Some(first))
}

#[cfg(not(unix))]
fn is_same_directory(_first: &Path, _second: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_folder_overlaps_what_holds_it_what_it_holds_and_itself() {
        let root = tempfile::tempdir().unwrap();
        let watched = root.path().join("incoming");
        fs::create_dir(&watched).unwrap();

        assert!(folders_overlap(&watched, &watched));
        assert!(folders_overlap(&watched, root.path()));
        assert!(folders_overlap(&watched, &watched.join("not yet made")));
        assert!(folders_overlap(&watched.join("../incoming"), &watched));
        assert!(!folders_overlap(
            &watched,
            &root.path().join("incoming copies")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_the_folder_overlaps_it() {
        let root = tempfile::tempdir().unwrap();
        let watched = root.path().join("incoming");
        fs::create_dir(&watched).unwrap();
        std::os::unix::fs::symlink(&watched, root.path().join("shortcut")).unwrap();

        assert!(folders_overlap(&root.path().join("shortcut/day"), &watched));
    }

    #[test]
    fn names_differing_only_in_case_are_one_folder_where_the_system_says_so() {
        let root = tempfile::tempdir().unwrap();

        let overlap = folders_overlap(&root.path().join("Photos"), &root.path().join("photos"));

        assert_eq!(overlap, cfg!(any(windows, target_os = "macos")));
    }
}
