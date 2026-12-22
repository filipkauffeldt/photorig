mod compare;
mod cursor;
mod filtering;
mod grid_viewport;
mod invariants;
mod order;
mod pending_view;
mod selection;
#[cfg(test)]
mod staging;
mod view;
mod zoom;

pub(super) use cursor::Travel;
pub(crate) use filtering::RangeInputs;
use filtering::Search;
use grid_viewport::GridViewport;
pub(super) use order::FolderRanks;
pub(crate) use order::{GridSection, Order, compare_in_sort_order};
pub(crate) use selection::Selection;
pub(crate) use view::ViewMode;
use zoom::Zoom;

use super::Filter;
use super::folder_list::RememberedView;

pub(crate) struct Browsing {
    cursor: usize,
    cursor_follows_the_first_photo: bool,
    cursor_follows_arrivals: bool,
    travel: Travel,
    view_mode: ViewMode,
    filter: Filter,
    order: Order,
    selection: Selection,
    search: Search,
    range_inputs: RangeInputs,
    pending_view: Option<RememberedView>,
    grid: GridViewport,
    compare_panes: Vec<usize>,
    zoom: Zoom,
}

impl Browsing {
    pub(super) fn new(grid_width: f32) -> Self {
        Self {
            cursor: 0,
            cursor_follows_the_first_photo: true,
            cursor_follows_arrivals: false,
            travel: Travel::Forward,
            view_mode: ViewMode::Grid,
            filter: Filter::default(),
            order: Order::default(),
            selection: Selection::default(),
            search: Search::default(),
            range_inputs: RangeInputs::default(),
            pending_view: None,
            grid: GridViewport::new(grid_width),
            compare_panes: Vec::new(),
            zoom: Zoom::default(),
        }
    }

    pub(super) fn start_on_another_folder(&mut self, photo_count: usize) {
        self.pending_view = None;
        self.compare_panes.clear();
        self.view_mode = ViewMode::Grid;
        self.filter = Filter::default();
        self.search = Search::default();
        self.range_inputs = RangeInputs::default();
        self.show_the_top_of_the_grid(photo_count);
    }
}
