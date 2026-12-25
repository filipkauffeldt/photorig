use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use photorig_core::path::display_path;
use photorig_core::{is_picture_path, is_video_path};
use photorig_meta::{MetadataChange, PhotoMetadata};

use super::in_camera_rating::read_photo_metadata_showing_the_in_camera_rating;
use super::store::SaveFence;
use crate::facts::is_jpeg;

#[derive(Debug, Clone)]
pub(super) struct SaveFailure {
    pub(super) change: MetadataChange,
    pub(super) reason: String,
}

// A file an operation is working on: its saves wait here until the operation says where it is.
#[derive(Default)]
struct HeldFile {
    changes: MetadataChange,
    raw_of_the_jpeg: Option<PathBuf>,
    before_the_operation: Option<PhotoMetadata>,
}

pub(super) struct HeldChange {
    pub(super) file: PathBuf,
    pub(super) raw_of_the_jpeg: Option<PathBuf>,
    pub(super) change: MetadataChange,
}

#[derive(Default)]
struct NotOnDisk {
    failures: BTreeMap<PathBuf, SaveFailure>,
    held: HashMap<PathBuf, HeldFile>,
    not_yet_logged: Vec<(PathBuf, String)>,
    revision: u64,
}

#[derive(Default)]
struct Shared {
    changes: Mutex<NotOnDisk>,
    released: Condvar,
}

// The changes themselves are changed by the metadata writer only, so they agree with what it
// still has to write.
#[derive(Clone, Default)]
pub(crate) struct UnsavedChanges(Arc<Shared>);

impl UnsavedChanges {
    pub(super) fn change_of(&self, file: &Path) -> Option<MetadataChange> {
        let unsaved = self.lock();
        unsaved
            .failures
            .get(file)
            .map(|failed| failed.change.clone())
    }

    pub(super) fn applied_to(
        &self,
        file: &Path,
        read: impl FnOnce(&Path) -> photorig_meta::Result<PhotoMetadata>,
    ) -> photorig_meta::Result<PhotoMetadata> {
        // Taken before the read, so a save landing in between is applied twice rather than missed.
        let failed = self.change_of(file);
        let held = self.held_change_of(file);
        let read_now = read(file);
        // Looked up after the read: without it, the read was over before the operation began on
        // this file; with it, the read may have raced the operation and is not used.
        let before_the_operation =
            (self.lock().held.get(file)).and_then(|held| held.before_the_operation.clone());
        let mut metadata = match before_the_operation {
            Some(metadata) => metadata,
            None => read_now?,
        };
        for change in failed.into_iter().chain(held) {
            change.apply_to(&mut metadata);
        }
        Ok(metadata)
    }

    pub(super) fn held_change_of(&self, file: &Path) -> Option<MetadataChange> {
        self.lock().held.get(file).map(|held| held.changes.clone())
    }

    pub(crate) fn remember_before_the_operation(&self, file: &Path) {
        let Ok(metadata) = read_photo_metadata_showing_the_in_camera_rating(file) else {
            return;
        };
        if let Some(held) = self.lock().held.get_mut(file) {
            held.before_the_operation = Some(metadata);
        }
    }

    pub(super) fn hold(&self, files: Vec<PathBuf>) {
        let held = files.into_iter().map(|file| (file, HeldFile::default()));
        self.lock().held.extend(held);
    }

    pub(super) fn holds_back(
        &self,
        file: &Path,
        raw_of_the_jpeg: Option<&Path>,
        change: &MetadataChange,
    ) -> bool {
        let mut unsaved = self.lock();
        let Some(held) = unsaved.held.get_mut(file) else {
            return false;
        };
        if let Some(raw) = raw_of_the_jpeg {
            held.raw_of_the_jpeg = Some(raw.to_owned());
        }
        held.changes = std::mem::take(&mut held.changes).followed_by(change);
        true
    }

    pub(super) fn held_changes(&self) -> Vec<HeldChange> {
        (self.lock().held.iter())
            .filter(|(_, held)| !held.changes.is_empty())
            .map(|(file, held)| HeldChange {
                file: file.clone(),
                raw_of_the_jpeg: held.raw_of_the_jpeg.clone(),
                change: held.changes.clone(),
            })
            .collect()
    }

    pub(crate) fn holds_changes(&self) -> bool {
        (self.lock().held.values()).any(|held| !held.changes.is_empty())
    }

    pub(super) fn release(&self) {
        self.lock().held.clear();
        self.0.released.notify_all();
    }

    fn wait_until_released(&self, photo: &Path) {
        let _released = (self.0.released)
            .wait_while(self.lock(), |unsaved| {
                unsaved.held.keys().any(|file| is_of_the_photo(file, photo))
            })
            .unwrap_or_else(PoisonError::into_inner);
    }

    pub(super) fn keep(&self, file: PathBuf, failure: SaveFailure) {
        let mut unsaved = self.lock();
        let newly_failed =
            (!unsaved.failures.contains_key(&file)).then(|| (file.clone(), failure.reason.clone()));
        unsaved.not_yet_logged.extend(newly_failed);
        unsaved.failures.insert(file, failure);
        unsaved.revision += 1;
    }

    pub(super) fn note_saved(&self, file: &Path) {
        let mut unsaved = self.lock();
        if unsaved.failures.remove(file).is_some() {
            unsaved.revision += 1;
        }
    }

    pub(super) fn follow_moves(&self, moves: &[(PathBuf, PathBuf)]) {
        let mut unsaved = self.lock();
        let moved: Vec<(PathBuf, SaveFailure)> = moves
            .iter()
            .filter_map(|(from, to)| Some((to.clone(), unsaved.failures.remove(from)?)))
            .collect();
        unsaved.revision += u64::from(!moved.is_empty());
        unsaved.failures.extend(moved);
    }

    pub(super) fn forget(&self, files: &[PathBuf]) {
        for file in files {
            self.note_saved(file);
        }
    }

    pub(crate) fn failed_changes(&self) -> Vec<(PathBuf, MetadataChange)> {
        (self.lock().failures.iter())
            .map(|(file, failed)| (file.clone(), failed.change.clone()))
            .collect()
    }

    // Only what had failed when it was asked about goes: what a later edit added stays unsaved.
    pub(super) fn discard(&self, asked: &[(PathBuf, MetadataChange)]) {
        let mut unsaved = self.lock();
        for (file, discarded) in asked {
            let Some(failed) = unsaved.failures.get_mut(file) else {
                continue;
            };
            failed.change = made_later(std::mem::take(&mut failed.change), discarded);
            if failed.change.is_empty() {
                unsaved.failures.remove(file);
            }
            unsaved.revision += 1;
        }
    }

    pub(super) fn files(&self) -> Vec<PathBuf> {
        self.lock().failures.keys().cloned().collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lock().failures.is_empty()
    }

    pub(crate) fn one_file_per_photo(&self) -> Vec<PathBuf> {
        one_file_per_photo(&self.files())
    }

    fn file_of_photo(&self, photo: &Path) -> Option<PathBuf> {
        self.files()
            .into_iter()
            .find(|file| is_of_the_photo(file, photo))
    }

    pub(crate) fn reason_of(&self, file: &Path) -> Option<String> {
        let unsaved = self.lock();
        unsaved
            .failures
            .get(file)
            .map(|failed| failed.reason.clone())
    }

    pub(crate) fn revision(&self) -> u64 {
        self.lock().revision
    }

    pub(crate) fn take_newly_failed(&self) -> Vec<(PathBuf, String)> {
        std::mem::take(&mut self.lock().not_yet_logged)
    }

    fn lock(&self) -> MutexGuard<'_, NotOnDisk> {
        self.0
            .changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub(crate) struct SaveCheck {
    saves_flushed: SaveFence,
    unsaved: UnsavedChanges,
}

impl SaveCheck {
    pub(super) fn after(saves_flushed: SaveFence, unsaved: UnsavedChanges) -> Self {
        Self {
            saves_flushed,
            unsaved,
        }
    }

    pub(crate) fn not_needed() -> Self {
        Self::after(SaveFence::already_passed(), UnsavedChanges::default())
    }

    pub(crate) fn refuse_unsaved(&self, photo: &Path) -> Result<(), String> {
        self.saves_flushed.wait();
        self.unsaved.wait_until_released(photo);
        match self.unsaved.file_of_photo(photo) {
            Some(file) => Err(format!(
                "the metadata of {} is not saved",
                display_path(&file)
            )),
            None => Ok(()),
        }
    }
}

pub(crate) fn one_file_per_photo(files: &[PathBuf]) -> Vec<PathBuf> {
    let other_than_jpeg: HashSet<(Option<&Path>, String)> = files
        .iter()
        .filter(|file| !is_jpeg(file) && !is_never_paired(file))
        .map(|file| folder_and_stem(file))
        .collect();
    files
        .iter()
        .filter(|file| !is_jpeg(file) || !other_than_jpeg.contains(&folder_and_stem(file)))
        .cloned()
        .collect()
}

fn made_later(failed: MetadataChange, discarded: &MetadataChange) -> MetadataChange {
    let values_of = |change: &MetadataChange| {
        let mut values = PhotoMetadata::default();
        change.apply_to(&mut values);
        values
    };
    let changed_since = MetadataChange::between(&values_of(discarded), &values_of(&failed));
    discarded
        .parts()
        .filter(|&part| !changed_since.changes(part))
        .fold(failed, MetadataChange::without)
}

fn is_of_the_photo(file: &Path, photo: &Path) -> bool {
    file == photo
        || (is_jpeg(file)
            && !is_never_paired(photo)
            && folder_and_stem(file) == folder_and_stem(photo))
}

// A video, TIFF, PNG or Photoshop file has no JPEG companion.
fn is_never_paired(file: &Path) -> bool {
    is_video_path(file) || is_picture_path(file)
}

fn folder_and_stem(file: &Path) -> (Option<&Path>, String) {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    (file.parent(), stem.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_is_not_held_back_by_the_unsaved_jpeg_of_its_name() {
        let unsaved = UnsavedChanges::default();
        let failure = SaveFailure {
            change: MetadataChange::default(),
            reason: "read only".to_owned(),
        };
        unsaved.keep(PathBuf::from("a.jpg"), failure);
        let check = SaveCheck::after(SaveFence::already_passed(), unsaved);

        assert!(check.refuse_unsaved(Path::new("a.MOV")).is_ok());
        assert!(check.refuse_unsaved(Path::new("a.NEF")).is_err());
    }

    #[test]
    fn a_jpeg_beside_a_tiff_of_its_name_is_a_photo_of_its_own() {
        let files = [PathBuf::from("a.jpg"), PathBuf::from("a.tif")];

        assert_eq!(one_file_per_photo(&files), files);
    }
}
