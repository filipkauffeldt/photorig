use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use photorig_core::ImageRecord;

pub(crate) type TrashFiles = fn(&[PathBuf]) -> std::io::Result<()>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum FileOpError {
    #[error("cannot move {from} to {to}")]
    Move {
        from: PathBuf,
        to: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot copy {from} to {to}")]
    Copy {
        from: PathBuf,
        to: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot delete {path}")]
    Delete {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: {reason}")]
    RejectedName { path: PathBuf, reason: &'static str },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MovedFile {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
}

pub(crate) fn trash_files(paths: &[PathBuf]) -> std::io::Result<()> {
    for path in paths {
        trash::delete(path).map_err(|error| std::io::Error::other(error.to_string()))?;
    }
    Ok(())
}

pub(crate) fn file_set_of(record: &ImageRecord) -> Vec<PathBuf> {
    let mut paths = vec![record.path.clone()];
    paths.extend(record.companion.clone());
    paths.extend(record.voice_memo.clone());
    let mut sidecars = Vec::new();
    for path in &paths {
        let sidecar = photorig_meta::sidecar_path_for(path);
        if !sidecars.contains(&sidecar) && sidecar.exists() {
            sidecars.push(sidecar);
        }
    }
    paths.extend(sidecars);
    paths
}

pub(crate) fn base_name_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn with_base(path: &Path, base: &str) -> PathBuf {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default();
    match extension.is_empty() {
        true => path.with_file_name(base),
        false => path.with_file_name(format!("{base}.{extension}")),
    }
}

pub(crate) fn unused_path(target: &Path) -> PathBuf {
    if !target.exists() {
        return target.to_owned();
    }
    let mut number = 1u32;
    loop {
        let suffixed = with_base(target, &format!("{}_{number}", base_name_of(target)));
        if !suffixed.exists() {
            return suffixed;
        }
        number += 1;
    }
}

pub(crate) fn rename_photo(
    record: &ImageRecord,
    new_base: &str,
) -> Result<Vec<MovedFile>, FileOpError> {
    if !is_safe_base(new_base) {
        return Err(FileOpError::RejectedName {
            path: record.path.clone(),
            reason: "the new name is empty or holds a path separator",
        });
    }
    let mut moves = Vec::new();
    for from in file_set_of(record) {
        let target = unused_path(&with_base(&from, new_base));
        move_file(&from, &target)?;
        moves.push(MovedFile { from, to: target });
    }
    Ok(moves)
}

pub(crate) fn move_photo(
    record: &ImageRecord,
    destination: &Path,
) -> Result<Vec<MovedFile>, FileOpError> {
    let mut moves = Vec::new();
    for from in file_set_of(record) {
        let target = unused_path(&destination.join(file_name_of(&from)));
        move_file(&from, &target)?;
        moves.push(MovedFile { from, to: target });
    }
    Ok(moves)
}

pub(crate) fn copy_photo(record: &ImageRecord, destination: &Path) -> Result<usize, FileOpError> {
    let mut copied = 0;
    for from in file_set_of(record) {
        let target = unused_path(&destination.join(file_name_of(&from)));
        std::fs::copy(&from, &target).map_err(|source| FileOpError::Copy {
            from: from.clone(),
            to: target.clone(),
            source,
        })?;
        copied += 1;
    }
    Ok(copied)
}

pub(crate) fn delete_photo(record: &ImageRecord, trash: TrashFiles) -> Result<(), FileOpError> {
    let files = file_set_of(record);
    trash(&files).map_err(|source| FileOpError::Delete {
        path: record.path.clone(),
        source,
    })
}

pub(crate) fn rename_back(moves: &[MovedFile]) -> Result<(), FileOpError> {
    for one in moves.iter().rev() {
        move_file(&one.to, &one.from)?;
    }
    Ok(())
}

fn move_file(from: &Path, to: &Path) -> Result<(), FileOpError> {
    let move_error = |source| FileOpError::Move {
        from: from.to_owned(),
        to: to.to_owned(),
        source,
    };
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == ErrorKind::CrossesDevices => std::fs::copy(from, to)
            .and_then(|_| std::fs::remove_file(from))
            .map_err(move_error),
        Err(source) => Err(move_error(source)),
    }
}

fn file_name_of(path: &Path) -> PathBuf {
    PathBuf::from(path.file_name().unwrap_or(path.as_os_str()))
}

fn is_safe_base(base: &str) -> bool {
    !base.trim().is_empty() && !base.contains(['/', '\\']) && base != "." && base != ".."
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::record_named;

    fn photo_in(folder: &Path, name: &str) -> ImageRecord {
        let mut record = record_named(name);
        record.path = folder.join(name);
        record
    }

    fn photo_with_companions(folder: &Path, base: &str) -> ImageRecord {
        let mut record = photo_in(folder, &format!("{base}.NEF"));
        for extension in ["jpg", "WAV"] {
            let path = folder.join(format!("{base}.{extension}"));
            std::fs::write(&path, b"companion").unwrap();
        }
        std::fs::write(folder.join(format!("{base}.xmp")), b"<x/>").unwrap();
        record.companion = Some(folder.join(format!("{base}.jpg")));
        record.voice_memo = Some(folder.join(format!("{base}.WAV")));
        record
    }

    fn existing(folder: &Path, name: &str) -> bool {
        folder.join(name).exists()
    }

    #[test]
    fn a_rename_carries_the_pair_the_memo_and_the_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");

        let moves = rename_photo(&record, "final").unwrap();

        assert_eq!(moves.len(), 4);
        assert!(existing(folder.path(), "final.NEF"));
        assert!(existing(folder.path(), "final.jpg"));
        assert!(existing(folder.path(), "final.WAV"));
        assert!(existing(folder.path(), "final.xmp"));
        assert!(!existing(folder.path(), "a.NEF"));
        assert!(!existing(folder.path(), "a.jpg"));
        assert!(!existing(folder.path(), "a.WAV"));
        assert!(!existing(folder.path(), "a.xmp"));
    }

    #[test]
    fn a_rename_carries_an_uppercase_sidecar_and_keeps_its_case() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("ND5_0836.NEF"), b"raw").unwrap();
        std::fs::write(folder.path().join("ND5_0836.XMP"), b"<x:xmpmeta/>").unwrap();
        let record = photo_in(folder.path(), "ND5_0836.NEF");

        rename_photo(&record, "final").unwrap();

        let mut names: Vec<String> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["final.NEF", "final.XMP"]);
    }

    #[test]
    fn a_clash_gets_a_numeric_suffix_and_never_overwrites() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"first").unwrap();
        std::fs::write(folder.path().join("b.NEF"), b"second").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        rename_photo(&record, "b").unwrap();

        assert_eq!(
            std::fs::read(folder.path().join("b.NEF")).unwrap(),
            b"second"
        );
        assert_eq!(
            std::fs::read(folder.path().join("b_1.NEF")).unwrap(),
            b"first"
        );
    }

    #[test]
    fn undoing_a_rename_puts_every_companion_back() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");

        let moves = rename_photo(&record, "final").unwrap();
        rename_back(&moves).unwrap();

        assert!(existing(folder.path(), "a.NEF"));
        assert!(existing(folder.path(), "a.jpg"));
        assert!(existing(folder.path(), "a.WAV"));
        assert!(existing(folder.path(), "a.xmp"));
        assert!(!existing(folder.path(), "final.NEF"));
    }

    #[test]
    fn a_move_lands_every_companion_in_the_destination() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();

        let moves = move_photo(&record, destination.path()).unwrap();

        assert_eq!(moves.len(), 4);
        assert!(existing(destination.path(), "a.NEF"));
        assert!(existing(destination.path(), "a.jpg"));
        assert!(existing(destination.path(), "a.WAV"));
        assert!(existing(destination.path(), "a.xmp"));
        assert!(!existing(folder.path(), "a.NEF"));
    }

    #[test]
    fn moving_onto_an_existing_name_suffices_instead_of_overwriting() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"one").unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(destination.path().join("a.NEF"), b"already there").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        move_photo(&record, destination.path()).unwrap();

        assert_eq!(
            std::fs::read(destination.path().join("a.NEF")).unwrap(),
            b"already there"
        );
        assert_eq!(
            std::fs::read(destination.path().join("a_1.NEF")).unwrap(),
            b"one"
        );
    }

    #[test]
    fn a_copy_leaves_the_originals_alone() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");
        let destination = tempfile::tempdir().unwrap();

        let copied = copy_photo(&record, destination.path()).unwrap();

        assert_eq!(copied, 4);
        assert!(existing(folder.path(), "a.NEF"));
        assert!(existing(destination.path(), "a.NEF"));
        assert!(existing(destination.path(), "a.jpg"));
        assert!(existing(destination.path(), "a.WAV"));
        assert!(existing(destination.path(), "a.xmp"));
    }

    #[test]
    fn a_delete_trashes_the_photo_and_its_companions_through_the_injected_trash() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_with_companions(folder.path(), "a");

        delete_photo(&record, remove_instead_of_trashing).unwrap();

        assert!(!existing(folder.path(), "a.NEF"));
        assert!(!existing(folder.path(), "a.jpg"));
        assert!(!existing(folder.path(), "a.WAV"));
        assert!(!existing(folder.path(), "a.xmp"));
    }

    fn remove_instead_of_trashing(paths: &[PathBuf]) -> std::io::Result<()> {
        for path in paths {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    #[test]
    fn a_missing_companion_is_simply_absent_from_the_file_set() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        let moves = rename_photo(&record, "renamed").unwrap();

        assert_eq!(moves.len(), 1);
        assert!(existing(folder.path(), "renamed.NEF"));
    }

    #[test]
    fn a_name_with_a_separator_is_rejected_before_anything_moves() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw").unwrap();
        let record = photo_in(folder.path(), "a.NEF");

        for base in ["../evil", "a/b", ".", "..", "  "] {
            assert!(rename_photo(&record, base).is_err(), "{base}");
        }

        assert!(existing(folder.path(), "a.NEF"));
    }
}
