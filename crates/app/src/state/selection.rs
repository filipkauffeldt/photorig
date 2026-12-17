use photorig_core::ImageId;

use super::{Selection, State};

impl State {
    pub(crate) fn selected_photos(&self) -> Vec<ImageId> {
        self.browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index))
            .map(|record| record.id)
            .collect()
    }

    pub(crate) fn select_several(&mut self, indices: Vec<usize>) {
        let mut selection = Selection::default();
        selection.select_each(
            indices
                .into_iter()
                .filter(|&index| index < self.photos.image_count()),
        );
        self.save_open_field_and_adopt(self.browsing.cursor(), selection);
    }

    pub(crate) fn save_open_field_and_adopt(&mut self, cursor: usize, selection: Selection) {
        let cursor = self.browsing.cursor_belonging_to(&selection, cursor);
        if self.browsing.is_already_at(cursor, &selection) {
            self.browsing.move_to(cursor, selection);
            return;
        }
        self.commit_open_field();
        self.browsing.move_to(cursor, selection);
        self.show_selection_in_inspector();
        if self.browsing.is_single_view() {
            self.load_loupe_window();
        }
    }

    fn show_selection_in_inspector(&mut self) {
        if self.browsing.has_several_selected()
            && !self.browsing.has_too_many_selected_to_summarize()
        {
            for index in self.browsing.action_targets() {
                self.open_metadata(index);
            }
        }
        self.show_current_photo_in_inspector();
    }
}
