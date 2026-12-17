use std::collections::HashSet;

use photorig_core::{Action, ImageId};
use rune::Tx;

use super::toast::UndoTarget;
use super::{Selection, State, ViewMode};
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
                self.show_history_change(undone, transaction);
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
                self.show_history_change(undone, transaction)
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
                self.show_history_change(redone, transaction)
            }
            Some(NextStep::Outside(OutsideStep::CaptureTimeShift)) => {
                self.redo_capture_time_shift(transaction)
            }
        }
    }

    fn show_history_change(&mut self, step: Option<Step>, transaction: &mut Tx) -> bool {
        self.adopt_marks_of_open_photos();
        let Some(step) = step else {
            self.refresh_inspector();
            return false;
        };
        self.dismiss_undo_toast();
        self.show_photos_changed_by(&step, transaction);
        self.refresh_inspector();
        true
    }

    fn show_photos_changed_by(&mut self, step: &Step, transaction: &mut Tx) {
        let touched = self.indices_of(step.photos());
        self.adopt_orientations_of(&touched);
        if step.changes_marks() {
            self.reorder(transaction);
        }
        let touched_in_view_order = self.in_view_order(&touched);
        let Some(&first) = touched_in_view_order.first() else {
            return;
        };
        let mut touched_selection = Selection::default();
        touched_selection.select_each(touched_in_view_order.iter().copied());
        if !self.already_shows(&touched_selection) {
            self.put_cursor_on(first, touched_selection);
        }
        if self.view_mode == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    fn already_shows(&self, touched: &Selection) -> bool {
        touched.contains(self.cursor) && touched.has_same_members(&self.selection)
    }

    fn indices_of(&self, photos: impl Iterator<Item = ImageId>) -> Vec<usize> {
        photos
            .filter_map(|photo| {
                let index = usize::try_from(photo.0).ok()?;
                let record = self.photos.records.get(index)?;
                (record.id == photo).then_some(index)
            })
            .collect()
    }

    fn adopt_orientations_of(&mut self, indices: &[usize]) {
        for &index in indices {
            let Some(marks) = self.metadata.marks(self.photos.records[index].id) else {
                continue;
            };
            match marks.orientation {
                Some(orientation) => self.photos.orientations.insert(index, orientation),
                None => self.photos.orientations.remove(&index),
            };
        }
    }

    fn in_view_order(&self, indices: &[usize]) -> Vec<usize> {
        let wanted: HashSet<usize> = indices.iter().copied().collect();
        self.order
            .visible()
            .iter()
            .copied()
            .filter(|index| wanted.contains(index))
            .collect()
    }

    fn put_cursor_on(&mut self, cursor: usize, selection: Selection) {
        match self.view_mode {
            ViewMode::Compare { .. } => self.focus(cursor),
            ViewMode::Grid | ViewMode::Single { .. } => {
                self.save_open_field_and_adopt(cursor, selection);
            }
        }
    }
}
