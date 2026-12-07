use cull_core::{Action, ImageId};
use rune::Tx;

use super::State;
use super::toast::UndoTarget;
use crate::metadata::{NextStep, OutsideStep, Step};

impl State {
    pub(super) fn undo_or_redo(&mut self, action: Action, transaction: &mut Tx) -> Option<bool> {
        match action {
            Action::Undo => Some(self.undo_latest_change(transaction)),
            Action::Redo => Some(self.redo_latest_change(transaction)),
            _ => None,
        }
    }

    pub(crate) fn undo_from_toast(&mut self, transaction: &mut Tx) {
        let Some(target) = self.toast.take().and_then(|toast| toast.undo) else {
            return;
        };
        self.commit_typing();
        match target {
            UndoTarget::Metadata(step) => {
                let undone = self.metadata.undo_step(step);
                self.show_history_change(undone);
            }
            UndoTarget::FileOperation => {
                self.undo_latest_file_operation(transaction);
            }
            UndoTarget::CaptureTime => {
                self.undo_capture_time_shift(transaction);
            }
        }
    }

    fn undo_latest_change(&mut self, transaction: &mut Tx) -> bool {
        self.commit_typing();
        match self.metadata.next_to_undo() {
            None => false,
            Some(NextStep::Metadata) => {
                let undone = self.metadata.undo_latest();
                self.show_history_change(undone)
            }
            Some(NextStep::Outside(OutsideStep::FileOperation)) => {
                self.undo_latest_file_operation(transaction)
            }
            Some(NextStep::Outside(OutsideStep::CaptureTimeShift)) => {
                self.undo_capture_time_shift(transaction)
            }
        }
    }

    fn redo_latest_change(&mut self, transaction: &mut Tx) -> bool {
        self.commit_typing();
        match self.metadata.next_to_redo() {
            None | Some(NextStep::Outside(OutsideStep::FileOperation)) => false,
            Some(NextStep::Metadata) => {
                let redone = self.metadata.redo_latest();
                self.show_history_change(redone)
            }
            Some(NextStep::Outside(OutsideStep::CaptureTimeShift)) => {
                self.redo_capture_time_shift(transaction)
            }
        }
    }

    fn show_history_change(&mut self, step: Option<Step>) -> bool {
        self.adopt_marks_of_open_photos();
        let Some(step) = step else {
            self.refresh_inspector();
            return false;
        };
        self.dismiss_undo_toast();
        let touched = self.indices_of(step.photos());
        self.adopt_orientations_of(&touched);
        self.refresh_inspector();
        true
    }

    fn indices_of(&self, photos: impl Iterator<Item = ImageId>) -> Vec<usize> {
        photos
            .filter_map(|photo| {
                let index = usize::try_from(photo.0).ok()?;
                let record = self.records.get(index)?;
                (record.id == photo).then_some(index)
            })
            .collect()
    }

    fn adopt_orientations_of(&mut self, indices: &[usize]) {
        for &index in indices {
            let Some(marks) = self.metadata.marks(self.records[index].id) else {
                continue;
            };
            match marks.orientation {
                Some(orientation) => self.orientations.insert(index, orientation),
                None => self.orientations.remove(&index),
            };
        }
    }
}
