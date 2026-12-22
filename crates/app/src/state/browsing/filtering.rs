use rune::TextEdit;

use super::{Browsing, Filter};
use crate::saved_filters::{SavedFilter, SentFilter};
use crate::state::{DetailFilters, MarkFilter, RangeBound};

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

#[derive(Default)]
pub(crate) struct RangeInputs {
    edits: [TextEdit; RangeBound::ALL.len()],
    being_typed_in: Option<RangeBound>,
}

impl RangeInputs {
    fn showing(details: &DetailFilters) -> Self {
        Self {
            edits: RangeBound::ALL.map(|bound| TextEdit::new(details.text(bound))),
            being_typed_in: None,
        }
    }

    pub(crate) fn edit(&self, bound: RangeBound) -> &TextEdit {
        &self.edits[bound as usize]
    }

    pub(crate) fn shows_as_wrong(&self, bound: RangeBound) -> bool {
        self.being_typed_in != Some(bound) && !bound.can_read(&self.edit(bound).text)
    }
}

impl Browsing {
    pub(crate) fn range_inputs(&self) -> &RangeInputs {
        &self.range_inputs
    }

    // `TextInput::on_edit` writes typed text through this borrow.
    pub(crate) fn range_field_mut(&mut self, bound: RangeBound) -> &mut TextEdit {
        &mut self.range_inputs.edits[bound as usize]
    }

    pub(in crate::state) fn show_bounds_of_the_filter(&mut self) {
        self.range_inputs = RangeInputs::showing(&self.filter.details);
    }

    pub(in crate::state) fn filter_by_the_typed_bound(&mut self, bound: RangeBound) {
        self.range_inputs.being_typed_in = Some(bound);
        let typed = self.range_inputs.edit(bound).text.clone();
        self.filter.details.set_text(bound, typed);
    }

    pub(crate) fn leave_range_field(&mut self, bound: RangeBound) {
        if self.range_inputs.being_typed_in == Some(bound) {
            self.range_inputs.being_typed_in = None;
        }
    }

    pub(in crate::state) fn clear_header_filters(&mut self) {
        self.filter.clear_header_filters();
        self.show_bounds_of_the_filter();
    }

    pub(in crate::state) fn switch_header_filters_off(&mut self) {
        self.filter.switch_header_filters_off();
        self.show_bounds_of_the_filter();
    }

    pub(in crate::state) fn clear_detail_filters(&mut self) {
        self.filter.details = DetailFilters::default();
        self.show_bounds_of_the_filter();
    }

    pub(in crate::state) fn toggle_lens_filter(&mut self, lens: &str) {
        self.filter.details.toggle_lens(lens);
    }

    pub(in crate::state) fn toggle_no_caption_filter(&mut self) {
        self.filter.details.no_caption = !self.filter.details.no_caption;
    }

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
        self.show_bounds_of_the_filter();
    }

    pub(super) fn show_filter_and_search(&mut self, filter: Filter, search_is_open: bool) {
        self.filter = filter;
        self.show_search_of_the_filter(search_is_open);
        self.show_bounds_of_the_filter();
    }

    fn show_search_of_the_filter(&mut self, open: bool) {
        self.search = Search::showing(open, &self.filter.search_text);
    }
}
