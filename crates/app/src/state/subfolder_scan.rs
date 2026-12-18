use std::cmp::Reverse;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};

use super::FolderRow;
use super::folder_list::describe_folder;
use crate::library;

pub(crate) fn folders_with_photos_below(
    root: &Path,
    is_cancelled: impl Fn() -> bool,
) -> Option<Vec<FolderRow>> {
    let folders = visible_folders_below(root, &is_cancelled)?;
    describe_those_with_photos(&folders, &is_cancelled)
}

fn visible_folders_below(root: &Path, is_cancelled: &impl Fn() -> bool) -> Option<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut unvisited = visible_subfolders_last_name_first(root);
    while let Some(folder) = unvisited.pop() {
        if is_cancelled() {
            return None;
        }
        unvisited.extend(visible_subfolders_last_name_first(&folder));
        found.push(folder);
    }
    Some(found)
}

fn describe_those_with_photos(
    folders: &[PathBuf],
    is_cancelled: &impl Fn() -> bool,
) -> Option<Vec<FolderRow>> {
    let mut with_photos = Vec::new();
    for folder in folders {
        if is_cancelled() {
            return None;
        }
        with_photos.extend(
            describe_folder(folder).filter(|row| row.photo_count.is_some_and(|count| count > 0)),
        );
    }
    Some(with_photos)
}

fn visible_subfolders_last_name_first(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut subfolders: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| is_a_real_folder(entry) && !is_hidden(entry))
        .map(|entry| entry.path())
        .collect();
    subfolders.sort_by_cached_key(|path| {
        let name = library::file_name(path);
        Reverse((name.to_lowercase(), name))
    });
    subfolders
}

fn is_a_real_folder(entry: &DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_dir())
}

fn is_hidden(entry: &DirEntry) -> bool {
    let is_dot_prefixed = entry.file_name().to_string_lossy().starts_with('.');
    is_dot_prefixed || has_a_hiding_attribute(entry)
}

#[cfg(windows)]
fn has_a_hiding_attribute(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;

    entry
        .metadata()
        .is_ok_and(|metadata| attributes_hide_a_folder(metadata.file_attributes()))
}

#[cfg(not(windows))]
fn has_a_hiding_attribute(_: &DirEntry) -> bool {
    false
}

#[cfg(any(windows, test))]
fn attributes_hide_a_folder(attributes: u32) -> bool {
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    attributes & (HIDDEN | SYSTEM) != 0
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;

    use super::*;

    fn tree(files: &[&str]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for file in files {
            let path = root.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        root
    }

    fn relative_to(root: &Path, folder: &Path) -> String {
        let below = folder.strip_prefix(root).unwrap();
        below.to_string_lossy().replace('\\', "/")
    }

    fn scanned_below(root: &Path) -> Vec<FolderRow> {
        folders_with_photos_below(root, || false).expect("nothing cancels the scan")
    }

    fn found_below(root: &Path) -> Vec<String> {
        scanned_below(root)
            .iter()
            .map(|row| relative_to(root, &row.path))
            .collect()
    }

    #[test]
    fn finds_folders_with_photos_at_any_depth_parents_before_their_children() {
        let root = tree(&["a/1.jpg", "a/b/2.NEF", "a/b/c/d/e/3.jpeg"]);

        assert_eq!(found_below(root.path()), ["a", "a/b", "a/b/c/d/e"]);
    }

    #[test]
    fn stops_looking_as_soon_as_it_is_cancelled() {
        let root = tree(&["a/1.jpg", "b/2.jpg", "c/3.jpg", "d/4.jpg"]);
        let times_asked = Cell::new(0);

        let found = folders_with_photos_below(root.path(), || {
            times_asked.set(times_asked.get() + 1);
            times_asked.get() > 2
        });

        assert_eq!(found, None);
        assert_eq!(times_asked.get(), 3);
    }

    #[test]
    fn leaves_out_the_chosen_folder_itself() {
        let root = tree(&["top.jpg", "Export/1.jpg"]);

        assert_eq!(found_below(root.path()), ["Export"]);
    }

    #[test]
    fn skips_folders_without_photos_but_looks_inside_them() {
        let root = tree(&[
            "notes/readme.txt",
            "sound/memo.WAV",
            "edits/selects/1.jpg",
            "empty/deeper/.keep",
        ]);

        assert_eq!(found_below(root.path()), ["edits/selects"]);
    }

    #[test]
    fn counts_photos_the_way_the_library_does() {
        let root = tree(&[
            "day/a.NEF",
            "day/a.jpg",
            "day/a.WAV",
            "day/b.jpg",
            "day/c.txt",
        ]);

        let found = scanned_below(root.path());

        assert_eq!(found[0].photo_count, Some(2));
        assert_eq!(found[0].name, "day");
    }

    #[test]
    fn skips_hidden_folders_and_everything_inside_them() {
        let root = tree(&[
            ".thumbnails/1.jpg",
            ".cache/visible/2.jpg",
            "kept/.trash/3.jpg",
            "kept/4.jpg",
        ]);

        assert_eq!(found_below(root.path()), ["kept"]);
    }

    #[test]
    fn scans_a_chosen_folder_that_is_itself_hidden() {
        let root = tree(&[".archive/day/1.jpg"]);

        assert_eq!(found_below(&root.path().join(".archive")), ["day"]);
    }

    #[test]
    fn folders_marked_hidden_or_system_on_windows_are_hidden() {
        const ARCHIVE_DIRECTORY: u32 = 0x10 | 0x20;

        assert!(!attributes_hide_a_folder(ARCHIVE_DIRECTORY));
        assert!(attributes_hide_a_folder(ARCHIVE_DIRECTORY | 0x2));
        assert!(attributes_hide_a_folder(ARCHIVE_DIRECTORY | 0x4));
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlinked_folders() {
        let elsewhere = tree(&["outside/1.jpg"]);
        let root = tree(&["real/2.jpg"]);
        std::os::unix::fs::symlink(elsewhere.path(), root.path().join("link")).unwrap();
        std::os::unix::fs::symlink(root.path(), root.path().join("real/loop")).unwrap();

        assert_eq!(found_below(root.path()), ["real"]);
    }

    #[test]
    fn lists_siblings_by_name_whatever_their_case() {
        let root = tree(&[
            "web/1.jpg",
            "Export/2.jpg",
            "edits/selects/3.jpg",
            "Export/b/4.jpg",
            "Export/A/5.jpg",
        ]);

        assert_eq!(
            found_below(root.path()),
            ["edits/selects", "Export", "Export/A", "Export/b", "web"]
        );
    }

    #[test]
    fn a_folder_that_cannot_be_listed_yields_nothing() {
        assert_eq!(scanned_below(&PathBuf::from("/no/such/folder")), []);
    }
}
