mod compare;
mod cursor;
mod grid_viewport;
mod invariants;
mod order;
mod pending_view;
mod search;
mod selection;
mod view;
mod zoom;

pub(super) use compare::panes_to_compare;
pub(super) use cursor::Travel;
use grid_viewport::GridViewport;
pub(super) use order::FolderRanks;
pub(crate) use order::{GridSection, Order, compare_in_sort_order};
pub(crate) use search::Search;
pub(crate) use selection::Selection;
pub(crate) use view::ViewMode;
use zoom::Zoom;

use super::Filter;
use super::folder_memory::RememberedView;

pub(crate) struct Browsing {
    pub(crate) cursor: usize,
    pub(super) cursor_follows_the_first_photo: bool,
    pub(super) cursor_follows_arrivals: bool,
    pub(super) travel: Travel,
    pub(crate) view_mode: ViewMode,
    pub(crate) filter: Filter,
    pub(crate) order: Order,
    pub(crate) selection: Selection,
    pub(crate) search: Search,
    pub(super) pending_view: Option<RememberedView>,
    pub(crate) grid: GridViewport,
    pub(crate) compare_panes: Vec<usize>,
    pub(crate) zoom: Zoom,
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
            pending_view: None,
            grid: GridViewport::new(grid_width),
            compare_panes: Vec::new(),
            zoom: Zoom::default(),
        }
    }
}
