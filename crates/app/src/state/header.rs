use super::mark_filter::{LABEL_OPTIONS, STAR_OPTIONS, TAG_OPTIONS};
use super::{Overlay, State};
use crate::theme::{size, space};

const FILTER_GROUPS: usize = 3;
const FILTER_BOXES: usize = FILTER_GROUPS + TAG_OPTIONS + STAR_OPTIONS + LABEL_OPTIONS;
const WRITTEN_OUT_FILTERS: f32 = FILTER_BOXES as f32 * size::FILTER_CELL
    + FILTER_GROUPS as f32 * (space::S + space::XL)
    + size::FILTER_CLEAR;
const TITLE_ROOM: f32 = size::BREADCRUMB_MIN + 2.0 * space::M + size::CAMERA_CHIP_MIN;

impl State {
    pub(crate) fn resize_header(&mut self, width: f32) {
        self.window.resize_header(width);
        if matches!(self.overlay, Overlay::Filters) && !self.header_folds_its_filters() {
            self.close_overlay();
        }
    }

    pub(crate) fn header_folds_its_filters(&self) -> bool {
        self.window.header_width() < self.header_width_that_writes_out_the_filters()
    }

    fn header_width_that_writes_out_the_filters(&self) -> f32 {
        let sidebar_toggle = (!self.settings.panels.sidebar).then_some(size::HEADER_SIDEBAR_TOGGLE);
        let parts = [
            TITLE_ROOM,
            WRITTEN_OUT_FILTERS,
            size::SORT_BUTTON,
            size::VIEW_SWITCHER,
            size::DOT_BUTTON,
        ];
        let widths = sidebar_toggle.into_iter().chain(parts);
        let widths_and_gaps: f32 = widths.map(|width| width + space::M).sum();
        widths_and_gaps - space::M + 2.0 * size::SHEET_PAD
    }
}
