use std::collections::BTreeSet;
use std::path::PathBuf;

use rune::Tx;

use super::capture_time_shift::SHIFT_RUNNING_NOTICE;
use super::photos::renames_by_origin;
use super::{BatchJobId, State};
use crate::file_ops::MovedFile;
use crate::metadata::SaveCheck;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoldingWork {
    FileOperation,
    Delete,
    CaptureTimeShift,
    Discard,
}

impl HoldingWork {
    fn refusal(self) -> &'static str {
        match self {
            Self::FileOperation => "Wait for the copy, move or rename in progress to finish",
            Self::Delete => "Wait for the delete in progress to finish",
            Self::CaptureTimeShift => SHIFT_RUNNING_NOTICE,
            Self::Discard => "Wait for the discard in progress to finish",
        }
    }
}

struct PhotoHold {
    work: HoldingWork,
    job: BatchJobId,
    files: Vec<PathBuf>,
}

// One operation at a time may write to the listed photos. Until it releases them, the saves of the
// files it names wait in the metadata writer, and no folder refresh runs.
#[derive(Default)]
pub(super) struct PhotoHolds {
    held: Option<PhotoHold>,
    refresh_is_waiting: bool,
    window_is_waiting_to_close: bool,
}

impl PhotoHolds {
    pub(super) fn work(&self) -> Option<HoldingWork> {
        self.held.as_ref().map(|hold| hold.work)
    }

    pub(super) fn postpone_the_refresh(&mut self) {
        self.refresh_is_waiting = true;
    }

    pub(super) fn photos_are_held(&self) -> bool {
        self.held.is_some()
    }
}

impl State {
    pub(super) fn refuse_while_photos_are_held(&mut self) -> bool {
        let Some(work) = self.holds.work() else {
            return false;
        };
        self.notices.show_notice(work.refusal().into());
        true
    }

    pub(super) fn hold_photos(&mut self, work: HoldingWork, job: BatchJobId, files: Vec<PathBuf>) {
        debug_assert!(
            !self.holds.photos_are_held(),
            "only one operation holds the photos at a time"
        );
        self.postpone_reading_the_folder_again();
        self.metadata.hold_saves(files.clone());
        if matches!(work, HoldingWork::FileOperation | HoldingWork::Delete) {
            self.uploads.hold(&files);
        }
        if matches!(work, HoldingWork::FileOperation) {
            self.uploads.save_that_held_photos_are_moving();
        }
        self.holds.held = Some(PhotoHold { work, job, files });
    }

    fn postpone_reading_the_folder_again(&mut self) {
        let was_refreshing = self.refresh.is_running();
        if was_refreshing {
            self.refresh.cancel();
        }
        if self.away_check.cancel() || was_refreshing {
            self.holds.postpone_the_refresh();
        }
    }

    pub(super) fn release_photos(&mut self, moves: &[MovedFile], deleted: Vec<PathBuf>) {
        let held_files = (self.holds.held.take()).map_or_else(Vec::new, |hold| hold.files);
        let renamed = moves.iter().map(|one| (one.from.clone(), one.to.clone()));
        self.metadata
            .release_saves(renamed.collect(), deleted.clone());
        self.uploads.marks.carry_marks_along(moves);
        self.release_the_uploads(moves, &deleted);
        self.adopt_moved_paths(&held_files, moves);
    }

    fn release_the_uploads(&mut self, moves: &[MovedFile], deleted: &[PathBuf]) {
        let check = match self.uploads.preparations.has_parked_work() {
            true => self.metadata.retry_unsaved_then_check(),
            false => SaveCheck::not_needed(),
        };
        self.uploads.release(moves, deleted, check);
        self.uploads.save_the_queue_if_changed();
    }

    fn adopt_moved_paths(&mut self, held_files: &[PathBuf], moves: &[MovedFile]) {
        if moves.is_empty() {
            return;
        }
        let renames = renames_by_origin(moves);
        let moved_or_held: BTreeSet<usize> = (renames.keys().copied())
            .chain(held_files.iter().map(PathBuf::as_path))
            .filter_map(|file| self.photos.index_of_path(file))
            .collect();
        for index in moved_or_held {
            self.adopt_renamed_paths(index, &renames);
        }
    }

    pub(super) fn resume_what_waited_for_the_photos(&mut self, transaction: &mut Tx) {
        if self.holds.photos_are_held() {
            return;
        }
        if std::mem::take(&mut self.holds.refresh_is_waiting) {
            self.rescan_in_background();
        }
        if std::mem::take(&mut self.holds.window_is_waiting_to_close) {
            self.close_unless_metadata_is_unsaved(transaction);
        }
    }

    // Quitting now would lose the edits that wait for the operation, and leave the saved uploads at
    // their old paths, so it is cancelled and the window closes once both are written. Asking a
    // second time does not wait.
    pub(super) fn close_once_held_work_is_written(&mut self) -> bool {
        let Some(job) = self.holds.held.as_ref().map(|hold| hold.job) else {
            return false;
        };
        self.metadata.wait_for_saves();
        let nothing_would_be_lost =
            !self.metadata.unsaved().holds_changes() && !self.uploads.holds_saved_uploads();
        if self.holds.window_is_waiting_to_close || nothing_would_be_lost {
            return false;
        }
        self.batch_jobs.cancel(job);
        self.holds.window_is_waiting_to_close = true;
        true
    }
}
