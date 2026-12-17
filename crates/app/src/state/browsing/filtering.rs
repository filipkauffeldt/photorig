use rune::TextEdit;

use super::{Browsing, Filter};
use crate::saved_filters::{SavedFilter, SentFilter};
use crate::state::MarkFilter;

pub(crate) struct Search {
    open: bool,
    edit: TextEdit,
}

impl Default for Search {
    fn default() -> Self {
        Self::showing(false, "")
    }
}

impl Search {
    fn showing(open: bool, text: &str) -> Self {
        Self {
            open,
            edit: TextEdit::new(text),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn edit(&self) -> &TextEdit {
        &self.edit
    }
}

impl Browsing {
    pub(crate) fn filter(&self) -> &Filter {
        &self.filter
    }

    pub(crate) fn search(&self) -> &Search {
        &self.search
    }

    // `TextInput::on_edit` writes typed text through this borrow.
    pub(crate) fn search_field_mut(&mut self) -> &mut TextEdit {
        &mut self.search.edit
    }

    pub(in crate::state) fn open_search(&mut self) {
        self.search.open = true;
        self.search.edit.focused = true;
    }

    pub(in crate::state) fn close_search(&mut self) {
        self.search = Search::default();
        self.filter.search_text.clear();
    }

    pub(in crate::state) fn search_for_the_typed_text(&mut self) {
        self.filter.search_text = self.search.edit.text.clone();
    }

    pub(in crate::state) fn change_mark_filter(&mut self, change: impl FnOnce(&mut MarkFilter)) {
        change(&mut self.filter.marks);
    }

    pub(in crate::state) fn clear_mark_filters(&mut self) {
        self.filter.clear_mark_filters();
    }

    pub(in crate::state) fn toggle_camera_filter(&mut self, camera: &str) {
        self.filter.toggle_camera(camera);
    }

    pub(in crate::state) fn stop_filtering_by_camera(&mut self) {
        self.filter.camera = None;
    }

    pub(in crate::state) fn stop_filtering_by_sent_status(&mut self) {
        self.filter.sent = SentFilter::Any;
    }

    pub(in crate::state) fn toggle_saved_filter(&mut self, saved: &SavedFilter) {
        self.filter = match saved.matches_active(&self.filter) {
            true => Filter::default(),
            false => saved.to_filter(),
        };
        self.show_search_of_the_filter(self.filter.searches());
    }

    pub(super) fn show_filter_and_search(&mut self, filter: Filter, search_is_open: bool) {
        self.filter = filter;
        self.show_search_of_the_filter(search_is_open);
    }

    fn show_search_of_the_filter(&mut self, open: bool) {
        self.search = Search::showing(open, &self.filter.search_text);
    }
}
