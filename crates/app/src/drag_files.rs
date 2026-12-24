use std::path::{Path, PathBuf};

use photorig_core::ImageRecord;
use photorig_core::path::canonicalize;
use rune::{DragItem, DragOperation};

pub(crate) fn drag_item_carrying(photos: &[&ImageRecord]) -> Option<DragItem> {
    let files = photos
        .iter()
        .flat_map(|record| files_that_belong_to(record))
        .fold(Vec::new(), without_repeats);
    let item = files
        .into_iter()
        .fold(DragItem::new(), |item, file| item.file(file));
    (!item.is_empty()).then(|| item.operation(DragOperation::Copy))
}

fn without_repeats(mut kept: Vec<PathBuf>, file: PathBuf) -> Vec<PathBuf> {
    if !kept.contains(&file) {
        kept.push(file);
    }
    kept
}

fn files_that_belong_to(record: &ImageRecord) -> Vec<PathBuf> {
    let photo_files: Vec<&Path> = std::iter::once(record.path.as_path())
        .chain(record.companion.as_deref())
        .collect();
    let sidecars = photo_files
        .iter()
        .map(|file| photorig_meta::sidecar_path_for(file));
    photo_files
        .iter()
        .map(|file| file.to_path_buf())
        .chain(sidecars)
        .filter_map(|file| canonicalize(&file).ok())
        .fold(Vec::new(), without_repeats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record_at(path: PathBuf) -> ImageRecord {
        ImageRecord {
            path,
            ..crate::state::tests::record_named("unused")
        }
    }

    fn touch(folder: &Path, names: &[&str]) {
        for name in names {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
    }

    fn names_of(item: &DragItem) -> Vec<String> {
        item.paths()
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn carries_the_raw_then_the_companion_jpeg_then_the_sidecar_once() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), &["a.NEF", "a.jpg", "a.xmp"]);
        let mut record = record_at(folder.path().join("a.NEF"));
        record.companion = Some(folder.path().join("a.jpg"));

        let item = drag_item_carrying(&[&record]).unwrap();

        assert_eq!(names_of(&item), ["a.NEF", "a.jpg", "a.xmp"]);
    }

    #[test]
    fn leaves_out_a_sidecar_that_does_not_exist() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), &["a.jpg"]);
        let record = record_at(folder.path().join("a.jpg"));

        let item = drag_item_carrying(&[&record]).unwrap();

        assert_eq!(names_of(&item), ["a.jpg"]);
    }

    #[test]
    fn carries_absolute_paths_with_symbolic_links_resolved() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), &["a.jpg"]);
        let record = record_at(folder.path().join("sub/../a.jpg"));
        std::fs::create_dir(folder.path().join("sub")).unwrap();

        let item = drag_item_carrying(&[&record]).unwrap();

        let wanted = canonicalize(&folder.path().join("a.jpg")).unwrap();
        assert_eq!(item.paths(), [wanted]);
    }

    #[test]
    fn carries_paths_other_programs_can_read_on_windows() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), &["a.NEF", "a.xmp"]);
        let record = record_at(folder.path().join("a.NEF"));

        let item = drag_item_carrying(&[&record]).unwrap();

        assert_eq!(item.paths().len(), 2);
        for path in item.paths() {
            assert!(!path.to_string_lossy().starts_with(r"\\?\"), "{path:?}");
        }
    }

    #[test]
    fn carries_nothing_when_no_file_is_left() {
        let record = record_at(PathBuf::from("/nowhere/at/all.jpg"));

        assert!(drag_item_carrying(&[&record]).is_none());
    }
}
