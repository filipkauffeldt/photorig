use std::fs;
use std::path::Path;

use crate::IngestError;
use crate::camera_folders::folders_to_walk;
use crate::listing::{FileKind, Shot, list_shots_in_filename_order};
use crate::rating::passes_rated_only;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileTypes {
    #[default]
    All,
    Raw,
    Jpeg,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LockFilter {
    #[default]
    All,
    LockedOnly,
    UnlockedOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShotKind {
    Raw,
    Jpeg,
    Other,
}

impl ShotKind {
    pub(crate) fn of(shot: &Shot) -> Self {
        match shot.primary.kind {
            FileKind::Raw => Self::Raw,
            FileKind::Jpeg => Self::Jpeg,
            FileKind::Heif
            | FileKind::OtherPhoto
            | FileKind::VoiceMemo
            | FileKind::CardSidecar
            | FileKind::Video
            | FileKind::Other => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IngestFilters {
    pub file_types: FileTypes,
    pub lock: LockFilter,
    pub rated_only: bool,
    pub skip_ingested: bool,
    pub copy_missing: bool,
}

impl Default for IngestFilters {
    fn default() -> Self {
        Self {
            file_types: FileTypes::All,
            lock: LockFilter::All,
            rated_only: false,
            skip_ingested: true,
            copy_missing: true,
        }
    }
}

impl IngestFilters {
    pub(crate) fn keeps_shot(&self, shot: &Shot) -> bool {
        self.keeps(ShotKind::of(shot), shot_is_locked(shot), || {
            passes_rated_only(shot)
        })
    }

    // Telling the rating reads the card, so it is asked only while the filter needs it.
    pub(crate) fn keeps(
        &self,
        kind: ShotKind,
        locked: bool,
        passes_rated_only: impl FnOnce() -> bool,
    ) -> bool {
        let type_keeps = match self.file_types {
            FileTypes::All => true,
            FileTypes::Raw => kind == ShotKind::Raw,
            FileTypes::Jpeg => kind == ShotKind::Jpeg,
        };
        let lock_keeps = match self.lock {
            LockFilter::All => true,
            LockFilter::LockedOnly => locked,
            LockFilter::UnlockedOnly => !locked,
        };
        type_keeps && lock_keeps && (!self.rated_only || passes_rated_only())
    }

    pub(crate) fn keep_shots(&self, shots: Vec<Shot>) -> Vec<Shot> {
        shots
            .into_iter()
            .filter(|shot| self.keeps_shot(shot))
            .collect()
    }
}

pub(crate) fn shot_is_locked(shot: &Shot) -> bool {
    shot.files().any(|file| file.locked)
}

pub(crate) fn reject_unreadable_locks(
    card_root: &Path,
    filters: &IngestFilters,
) -> Result<(), IngestError> {
    if filters.lock == LockFilter::All {
        return Ok(());
    }
    let mut folders = folders_to_walk(card_root).map_err(|source| IngestError::ListCard {
        path: card_root.to_owned(),
        source,
    })?;
    let probed = folders.swap_remove(0).path;
    match folder_allows_writes(&probed) {
        None | Some(true) => Ok(()),
        Some(false) => Err(IngestError::LocksUnreadable(probed)),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CardFileCount {
    pub total: u32,
    pub kept: u32,
}

pub fn count_files_on_card(
    card_root: &Path,
    filters: &IngestFilters,
) -> Result<CardFileCount, IngestError> {
    let shots = list_shots_in_filename_order(card_root)?;
    Ok(counted_shots(&shots, filters))
}

pub(crate) fn counted_shots(shots: &[Shot], filters: &IngestFilters) -> CardFileCount {
    let files_of = |shot: &Shot| shot.files().count() as u32;
    CardFileCount {
        total: shots.iter().map(files_of).sum(),
        kept: shots
            .iter()
            .filter(|shot| filters.keeps_shot(shot))
            .map(files_of)
            .sum(),
    }
}

#[cfg(unix)]
fn folder_allows_writes(folder: &Path) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(folder).ok()?.permissions().mode();
    Some(mode & 0o222 != 0)
}

#[cfg(windows)]
fn folder_allows_writes(folder: &Path) -> Option<bool> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
    let attributes = fs::metadata(folder).ok()?.file_attributes();
    Some(attributes & FILE_ATTRIBUTE_READONLY == 0)
}

#[cfg(not(any(unix, windows)))]
fn folder_allows_writes(_folder: &Path) -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn write(root: &Path, relative_path: &str) -> std::path::PathBuf {
        let path = root.join(relative_path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"x").unwrap();
        path
    }

    #[test]
    fn file_types_keep_raw_shots_with_their_attachments_and_drop_the_rest() {
        let card = tempfile::tempdir().unwrap();
        write(card.path(), "DCIM/100/DSC_0001.NEF");
        write(card.path(), "DCIM/100/DSC_0001.JPG");
        write(card.path(), "DCIM/100/DSC_0002.NEF");
        write(card.path(), "DCIM/100/DSC_0003.JPG");
        write(card.path(), "DCIM/100/DSC_0004.WAV");
        write(card.path(), "DCIM/100/DSC_0005.MOV");
        let shots = list_shots_in_filename_order(card.path()).unwrap();

        let kept = |filters: &IngestFilters| {
            filters
                .keep_shots(shots.clone())
                .iter()
                .map(|shot| shot.primary.stem())
                .collect::<Vec<_>>()
        };
        let all = IngestFilters {
            file_types: FileTypes::All,
            ..IngestFilters::default()
        };
        let raw = IngestFilters {
            file_types: FileTypes::Raw,
            ..IngestFilters::default()
        };
        let jpeg = IngestFilters {
            file_types: FileTypes::Jpeg,
            ..IngestFilters::default()
        };

        assert_eq!(
            kept(&all),
            ["DSC_0001", "DSC_0002", "DSC_0003", "DSC_0004", "DSC_0005"]
        );
        assert_eq!(kept(&raw), ["DSC_0001", "DSC_0002"]);
        assert_eq!(kept(&jpeg), ["DSC_0003"]);
        assert_eq!(counted_shots(&shots, &all).kept, 6);
        assert_eq!(
            counted_shots(&shots, &raw),
            CardFileCount { total: 6, kept: 3 }
        );
        assert_eq!(
            counted_shots(&shots, &jpeg),
            CardFileCount { total: 6, kept: 1 }
        );
    }

    #[cfg(unix)]
    #[test]
    fn lock_filters_pick_protected_files_and_a_pair_locked_through_its_jpeg_stays_with_raw() {
        let card = tempfile::tempdir().unwrap();
        write(card.path(), "DCIM/100/DSC_0001.NEF");
        let locked_jpeg = write(card.path(), "DCIM/100/DSC_0001.JPG");
        write(card.path(), "DCIM/100/DSC_0002.NEF");
        fs::set_permissions(&locked_jpeg, fs::Permissions::from_mode(0o444)).unwrap();
        let shots = list_shots_in_filename_order(card.path()).unwrap();

        let locked_only = IngestFilters {
            lock: LockFilter::LockedOnly,
            ..IngestFilters::default()
        };
        let unlocked_only = IngestFilters {
            lock: LockFilter::UnlockedOnly,
            ..IngestFilters::default()
        };
        let raw_and_locked = IngestFilters {
            file_types: FileTypes::Raw,
            lock: LockFilter::LockedOnly,
            ..IngestFilters::default()
        };

        assert_eq!(
            locked_only
                .keep_shots(shots.clone())
                .iter()
                .map(|shot| shot.files().count())
                .collect::<Vec<_>>(),
            [2]
        );
        assert_eq!(unlocked_only.keep_shots(shots.clone()).len(), 1);
        assert_eq!(raw_and_locked.keep_shots(shots).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_without_write_bits_cannot_have_its_locks_told_apart() {
        let card = tempfile::tempdir().unwrap();
        let dcim = card.path().join("DCIM");
        fs::create_dir_all(&dcim).unwrap();
        fs::set_permissions(&dcim, fs::Permissions::from_mode(0o555)).unwrap();

        let locked_only = IngestFilters {
            lock: LockFilter::LockedOnly,
            ..IngestFilters::default()
        };
        let all = IngestFilters::default();

        assert!(matches!(
            reject_unreadable_locks(card.path(), &locked_only),
            Err(IngestError::LocksUnreadable(_))
        ));
        assert!(reject_unreadable_locks(card.path(), &all).is_ok());

        fs::set_permissions(&dcim, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
