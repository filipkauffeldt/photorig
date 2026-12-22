use crate::metadata::KEPT_UNDO_STEPS;

use super::super::capture_time_shift::CaptureTimeStep;
use super::FileHistory;

#[derive(Default)]
pub(super) struct CaptureTimeHistory {
    done: Vec<CaptureTimeStep>,
    undone: Vec<CaptureTimeStep>,
}

impl FileHistory {
    pub(crate) fn remember_capture_time_shift(&mut self, step: CaptureTimeStep) {
        self.capture_time_history.done.push(step);
        self.capture_time_history.undone.clear();
        if self.capture_time_history.done.len() > KEPT_UNDO_STEPS {
            self.capture_time_history.done.remove(0);
        }
    }

    pub(crate) fn forget_capture_time_shifts(&mut self) {
        self.capture_time_history = CaptureTimeHistory::default();
    }

    pub(crate) fn take_latest_capture_time_shift(&mut self) -> Option<CaptureTimeStep> {
        self.capture_time_history.done.pop()
    }

    pub(crate) fn note_capture_time_shift_undone(&mut self, step: CaptureTimeStep) {
        self.capture_time_history.undone.push(step);
    }

    pub(crate) fn take_redone_capture_time_shift(&mut self) -> Option<CaptureTimeStep> {
        self.capture_time_history.undone.pop()
    }

    pub(crate) fn note_capture_time_shift_redone(&mut self, step: CaptureTimeStep) {
        self.capture_time_history.done.push(step);
    }
}
