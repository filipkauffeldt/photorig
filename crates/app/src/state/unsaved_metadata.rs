use std::collections::HashSet;
use std::path::{Path, PathBuf};

use photorig_core::ImageId;
use photorig_meta::MetadataChange;
use rune::Tx;

use super::changed_while_away::ChangedPhoto;
use super::{FolderList, HoldingWork, JobProgress, Overlay, Photos, State};
use crate::error::AppError;
use crate::library::file_name;
use crate::metadata::one_file_per_photo;
use crate::problem::Problem;
use crate::view_text::counted;

const DISCARD_JOB_LABEL: &str = "Discarding changes";

#[derive(Default)]
pub(crate) struct DiscardQuestion {
    asked: Vec<(PathBuf, MetadataChange)>,
    subject: String,
}

impl DiscardQuestion {
    pub(crate) fn subject(&self) -> &str {
        &self.subject
    }
}

fn name_or_count(asked: &[(PathBuf, MetadataChange)], photos: &Photos) -> String {
    let files: Vec<PathBuf> = asked.iter().map(|(file, _)| file.clone()).collect();
    match one_file_per_photo(&files).as_slice() {
        [only] => file_name(only),
        several => {
            let noun = photos.noun_for(several.iter().map(PathBuf::as_path));
            counted(several.len(), noun)
        }
    }
}

impl State {
    pub(crate) fn unsaved_metadata_notice(&self) -> Option<String> {
        match self.metadata.unsaved().one_file_per_photo().as_slice() {
            [] => None,
            [only] => Some(not_saved(only)),
            several => {
                let noun = self.photos.noun_for(several.iter().map(PathBuf::as_path));
                Some(format!("{} not saved", counted(several.len(), noun)))
            }
        }
    }

    pub(crate) fn unsaved_photo_count_line(&self) -> Option<String> {
        let files = self.metadata.unsaved().one_file_per_photo();
        let noun = self.photos.noun_for(files.iter().map(PathBuf::as_path));
        (!files.is_empty()).then(|| format!("{} not saved", counted(files.len(), noun)))
    }

    pub(super) fn unsaved_metadata_detail(&self) -> Option<String> {
        let unsaved = self.metadata.unsaved();
        unsaved.reason_of(unsaved.one_file_per_photo().first()?)
    }

    pub(crate) fn retry_unsaved_metadata(&mut self) {
        self.metadata.retry_unsaved();
    }

    pub(super) fn log_newly_unsaved_metadata(&mut self) {
        for (file, reason) in self.metadata.unsaved().take_newly_failed() {
            self.notices
                .log_problem(&Problem::new(not_saved(&file), reason));
        }
    }

    pub(crate) fn ask_to_discard_unsaved_metadata(&mut self) {
        if self.refuse_while_photos_are_held() || self.refuse_while_a_batch_waits_for_opens() {
            return;
        }
        let asked = self.metadata.unsaved().failed_changes();
        if !asked.is_empty() {
            let subject = name_or_count(&asked, &self.photos);
            let question = DiscardQuestion { asked, subject };
            self.overlay.open_over(Overlay::ConfirmDiscard(question));
        }
    }

    pub(crate) fn discard_unsaved_metadata(&mut self) {
        let Overlay::ConfirmDiscard(question) = &mut self.overlay.top else {
            return;
        };
        let mut asked = std::mem::take(question).asked;
        self.close_the_top_dialog();
        if self.refuse_while_photos_are_held() {
            return;
        }
        let unsaved = self.metadata.unsaved();
        asked.retain(|(file, _)| unsaved.reason_of(file).is_some());
        let files: HashSet<PathBuf> = asked.iter().map(|(file, _)| file.clone()).collect();
        let photos = self.photos.indices_with_any_of_the_files(&files);
        self.forget_history_of_photos_at(&photos);
        self.notices.dismiss_metadata_undo_toast();
        self.metadata.discard_unsaved(asked);
        self.folder_list
            .forget_readings_of_folders_holding(files.iter().map(PathBuf::as_path));
        self.read_discarded_photos_again(photos);
    }

    pub(super) fn show_photos_read_after_discard(
        &mut self,
        changed: Vec<ChangedPhoto>,
        transaction: &mut Tx,
    ) {
        let paths: Vec<PathBuf> = changed.iter().map(|one| one.rescanned.path()).collect();
        let still_listed: Vec<ChangedPhoto> = (changed.into_iter())
            .filter_map(|one| {
                let index = self.photos.index_of_path(&one.rescanned.path())?;
                Some(ChangedPhoto { index, ..one })
            })
            .collect();
        let indices: Vec<usize> = still_listed.iter().map(|one| one.index).collect();
        self.forget_history_of_photos_at(&indices);
        // Leaving a folder while its photos were read kept what they showed then.
        self.folder_list
            .forget_readings_of_folders_holding(paths.iter().map(PathBuf::as_path));
        self.show_changed_photos(still_listed, transaction);
        self.release_photos(&[], Vec::new());
    }

    fn forget_history_of_photos_at(&mut self, indices: &[usize]) {
        let photos: HashSet<ImageId> = (indices.iter())
            .filter_map(|&index| Some(self.photos.record(index)?.id))
            .collect();
        self.metadata.forget_history_of(&photos);
    }

    // The photos are held meanwhile, so no file operation moves them and later edits are not
    // missed by the read.
    fn read_discarded_photos_again(&mut self, indices: Vec<usize>) {
        let listed: Vec<usize> = (indices.into_iter())
            .filter(|&index| !self.photos.placeholders().contains(index))
            .collect();
        if listed.is_empty() {
            return;
        }
        let files = (listed.iter())
            .filter_map(|&index| self.photos.record(index))
            .flat_map(|record| [Some(record.path.clone()), record.companion.clone()])
            .flatten()
            .collect();
        let progress = JobProgress::Indeterminate;
        let job = self.batch_jobs.start(DISCARD_JOB_LABEL, progress, false);
        self.hold_photos(HoldingWork::Discard, job.id(), files);
        let saves_flushed = self.metadata.fence_saves();
        if let Err(source) = self.read_again_after_discard(&listed, saves_flushed, job) {
            self.release_photos(&[], Vec::new());
            self.notices.report_problem(
                "Cannot read the photos again",
                &AppError::SpawnWorkerThread { source },
            );
        }
    }
}

impl FolderList {
    fn forget_readings_of_folders_holding<'file>(
        &mut self,
        files: impl Iterator<Item = &'file Path>,
    ) {
        let folders: HashSet<&Path> = files.filter_map(Path::parent).collect();
        for folder in folders {
            self.forget_the_readings_of(folder);
        }
    }
}

fn not_saved(file: &Path) -> String {
    format!("Metadata not saved: {}", file_name(file))
}
