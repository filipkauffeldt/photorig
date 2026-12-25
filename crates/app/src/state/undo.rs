use std::collections::HashSet;

use photorig_core::Action;
use rune::Tx;

use super::notices::UndoTarget;
use super::{Browsing, Selection, State, ViewMode};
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
        let Some(target) = self.notices.take_undo_target() else {
            return;
        };
        self.keep_open_crop();
        self.commit_typing();
        match target {
            UndoTarget::Metadata(step) => {
                let undone = self.metadata.undo_step(step);
                self.show_history_change(undone, transaction);
            }
            UndoTarget::FileOperation => {
                self.undo_latest_file_operation();
            }
            UndoTarget::CaptureTime => {
                self.undo_capture_time_shift(transaction);
            }
        }
    }

    fn undo_latest_change(&mut self, transaction: &mut Tx) -> bool {
        // Undoing an earlier step instead would leave the paste to land afterwards.
        if self.cancel_the_crop_paste_being_read() {
            return true;
        }
        self.commit_typing();
        match self.metadata.next_to_undo() {
            None => false,
            Some(NextStep::Metadata) => {
                let undone = self.metadata.undo_latest();
                self.show_history_change(undone, transaction)
            }
            Some(NextStep::Outside(OutsideStep::FileOperation)) => {
                self.undo_latest_file_operation()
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
        self.photos.adopt_marks_of_open_photos(&self.metadata);
        let Some(step) = step else {
            self.refresh_inspector();
            return false;
        };
        self.notices.dismiss_undo_toast();
        self.show_photos_changed_by(&step, transaction);
        self.refresh_inspector();
        true
    }

    fn show_photos_changed_by(&mut self, step: &Step, transaction: &mut Tx) {
        let touched = self.photos.indices_of(step.photos());
        self.adopt_orientations_and_crops_of(&touched);
        if step.changes_marks() || self.browsing.filter().details.no_caption {
            self.reorder(transaction);
        }
        let touched_in_view_order = self.browsing.in_view_order(&touched);
        let Some(&first) = touched_in_view_order.first() else {
            return;
        };
        let mut touched_selection = Selection::default();
        touched_selection.select_each(touched_in_view_order.iter().copied());
        if !self.browsing.already_shows(&touched_selection) {
            self.put_cursor_on(first, touched_selection);
        }
        if self.browsing.view_mode() == ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    fn adopt_orientations_and_crops_of(&mut self, indices: &[usize]) {
        for &index in indices {
            let photo = self.photos.records()[index].id;
            if let Some(marks) = self.metadata.marks(photo) {
                self.photos.adopt_orientation(index, marks.orientation);
            }
            if let Some(stated) = self.metadata.crop(photo) {
                self.photos.adopt_crop(photo, stated);
            }
        }
    }

    fn put_cursor_on(&mut self, cursor: usize, selection: Selection) {
        match self.browsing.view_mode() {
            ViewMode::Compare { .. } => self.focus(cursor),
            ViewMode::Grid | ViewMode::Single { .. } => {
                self.save_open_field_and_adopt(cursor, selection);
            }
        }
    }
}

impl Browsing {
    fn already_shows(&self, touched: &Selection) -> bool {
        touched.contains(self.cursor()) && touched.has_same_members(self.selection())
    }

    fn in_view_order(&self, indices: &[usize]) -> Vec<usize> {
        let wanted: HashSet<usize> = indices.iter().copied().collect();
        self.order()
            .visible()
            .iter()
            .copied()
            .filter(|index| wanted.contains(index))
            .collect()
    }
}
