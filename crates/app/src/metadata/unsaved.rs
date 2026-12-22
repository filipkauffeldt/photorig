use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photorig_core::path::display_path;
use photorig_meta::{MetadataChange, PhotoMetadata};

use super::store::SaveFence;
use crate::facts::is_jpeg;

#[derive(Debug, Clone)]
pub(super) struct SaveFailure {
    pub(super) change: MetadataChange,
    pub(super) reason: String,
}

#[derive(Default)]
struct Failures {
    by_file: BTreeMap<PathBuf, SaveFailure>,
    not_yet_logged: Vec<(PathBuf, String)>,
    revision: u64,
}

// Only the metadata writer changes this, so it agrees with what the writer still has to write.
#[derive(Clone, Default)]
pub(crate) struct UnsavedChanges(Arc<Mutex<Failures>>);

impl UnsavedChanges {
    pub(super) fn change_of(&self, file: &Path) -> Option<MetadataChange> {
        let failures = self.lock();
        failures
            .by_file
            .get(file)
            .map(|failed| failed.change.clone())
    }

    pub(super) fn applied_to(
        &self,
        file: &Path,
        read: impl FnOnce(&Path) -> photorig_meta::Result<PhotoMetadata>,
    ) -> photorig_meta::Result<PhotoMetadata> {
        // Taken before the read, so a save landing in between is applied twice rather than missed.
        let unsaved = self.change_of(file);
        let mut metadata = read(file)?;
        if let Some(change) = unsaved {
            change.apply_to(&mut metadata);
        }
        Ok(metadata)
    }

    pub(super) fn keep(&self, file: PathBuf, failure: SaveFailure) {
        let mut failures = self.lock();
        let newly_failed =
            (!failures.by_file.contains_key(&file)).then(|| (file.clone(), failure.reason.clone()));
        failures.not_yet_logged.extend(newly_failed);
        failures.by_file.insert(file, failure);
        failures.revision += 1;
    }

    pub(super) fn note_saved(&self, file: &Path) {
        let mut failures = self.lock();
        if failures.by_file.remove(file).is_some() {
            failures.revision += 1;
        }
    }

    pub(super) fn follow_moves(&self, moves: &[(PathBuf, PathBuf)]) {
        let mut failures = self.lock();
        let moved: Vec<(PathBuf, SaveFailure)> = moves
            .iter()
            .filter_map(|(from, to)| Some((to.clone(), failures.by_file.remove(from)?)))
            .collect();
        failures.revision += u64::from(!moved.is_empty());
        failures.by_file.extend(moved);
    }

    pub(super) fn forget(&self, files: &[PathBuf]) {
        for file in files {
            self.note_saved(file);
        }
    }

    pub(super) fn files(&self) -> Vec<PathBuf> {
        self.lock().by_file.keys().cloned().collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lock().by_file.is_empty()
    }

    pub(crate) fn one_file_per_photo(&self) -> Vec<PathBuf> {
        let files = self.files();
        let other_than_jpeg: HashSet<(Option<&Path>, String)> = files
            .iter()
            .filter(|file| !is_jpeg(file))
            .map(|file| folder_and_stem(file))
            .collect();
        files
            .iter()
            .filter(|file| !is_jpeg(file) || !other_than_jpeg.contains(&folder_and_stem(file)))
            .cloned()
            .collect()
    }

    fn file_of_photo(&self, photo: &Path) -> Option<PathBuf> {
        let is_of_the_photo = |file: &PathBuf| {
            file == photo || (is_jpeg(file) && folder_and_stem(file) == folder_and_stem(photo))
        };
        self.files().into_iter().find(is_of_the_photo)
    }

    pub(crate) fn reason_of(&self, file: &Path) -> Option<String> {
        let failures = self.lock();
        failures
            .by_file
            .get(file)
            .map(|failed| failed.reason.clone())
    }

    pub(crate) fn revision(&self) -> u64 {
        self.lock().revision
    }

    pub(crate) fn take_newly_failed(&self) -> Vec<(PathBuf, String)> {
        std::mem::take(&mut self.lock().not_yet_logged)
    }

    fn lock(&self) -> MutexGuard<'_, Failures> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
        match self.unsaved.file_of_photo(photo) {
            Some(file) => Err(format!(
                "the metadata of {} is not saved",
                display_path(&file)
            )),
            None => Ok(()),
        }
    }
}

fn folder_and_stem(file: &Path) -> (Option<&Path>, String) {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    (file.parent(), stem.to_lowercase())
}
