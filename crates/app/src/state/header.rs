use super::mark_filter::{FLAG_OPTIONS, LABEL_OPTIONS, MOST_STARS};
use super::{Overlay, State};
use crate::theme::{size, space};

const FILTER_CELLS: usize = FLAG_OPTIONS + LABEL_OPTIONS;
const FILTER_DIVIDERS: usize = 3;
const GAPS_BETWEEN_FILTER_PARTS: usize = 7;
const WRITTEN_OUT_FILTERS: f32 = FILTER_CELLS as f32 * size::FILTER_CELL
    + MOST_STARS as f32 * size::FILTER_STAR
    + FILTER_DIVIDERS as f32 * size::HAIRLINE
    + GAPS_BETWEEN_FILTER_PARTS as f32 * space::M
    + size::DOT_BUTTON
    + size::FILTER_CLEAR;
const TITLE_ROOM: f32 = size::BREADCRUMB_MIN + 2.0 * space::M + size::CAMERA_CHIP_MIN;

pub(crate) fn header_folds_its_filters(header_width: f32, sidebar_shown: bool) -> bool {
    header_width
        < header_width_that_writes_out_the_filters(
            sidebar_shown,
            TITLE_ROOM,
            size::SORT_ICON_BUTTON,
        )
}

pub(crate) fn header_shortens_its_sort(
    header_width: f32,
    sidebar_shown: bool,
    title_width: f32,
) -> bool {
    header_folds_its_filters(header_width, sidebar_shown)
        || header_width
            < header_width_that_writes_out_the_filters(
                sidebar_shown,
                title_width,
                size::SORT_BUTTON,
            )
}

fn header_width_that_writes_out_the_filters(
    sidebar_shown: bool,
    title_width: f32,
    sort_width: f32,
) -> f32 {
    let sidebar_toggle = (!sidebar_shown).then_some(size::HEADER_SIDEBAR_TOGGLE);
    let parts = [
        title_width,
        WRITTEN_OUT_FILTERS,
        sort_width,
        size::VIEW_SWITCHER,
        size::DOT_BUTTON,
    ];
    let widths = sidebar_toggle.into_iter().chain(parts);
    let widths_and_gaps: f32 = widths.map(|width| width + space::M).sum();
    widths_and_gaps - space::M + 2.0 * size::SHEET_PAD
}

impl State {
    pub(crate) fn resize_header(&mut self, width: f32) {
        let folded_before = self.header_is_folded();
        self.window.resize_header(width);
        if matches!(self.overlay.top, Overlay::Filters) && folded_before && !self.header_is_folded()
        {
            self.close_overlay();
        }
    }

    pub(crate) fn header_is_folded(&self) -> bool {
        header_folds_its_filters(self.window.header_width(), self.window.panels.sidebar)
    }
}
