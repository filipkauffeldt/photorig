use photorig_core::ImageId;

use super::{Browsing, Photos, Selection, State};

pub(crate) fn selected_photos(photos: &Photos, browsing: &Browsing) -> Vec<ImageId> {
    browsing
        .action_targets()
        .into_iter()
        .filter_map(|index| photos.record(index))
        .map(|record| record.id)
        .collect()
}

impl State {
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
        self.open_summarized_selection();
        self.show_current_photo_in_inspector();
    }

    pub(super) fn open_summarized_selection(&mut self) {
        self.background_opens.selection = None;
        let summarized = self.settings.panels.metadata
            && self.browsing.has_several_selected()
            && !self.browsing.has_too_many_selected_to_summarize();
        if !summarized {
            return;
        }
        let unopened = self.unopened_among(&self.browsing.action_targets());
        self.background_opens.selection = self.open_without_blocking_beyond_a_few(&unopened);
    }
}
