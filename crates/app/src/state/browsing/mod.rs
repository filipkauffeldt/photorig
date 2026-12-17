use super::folder_memory::RememberedView;
use super::{Filter, GridViewport, Order, Search, Selection, ViewMode, Zoom};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Travel {
    Forward,
    Backward,
}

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

    pub(super) fn note_travel_to(&mut self, cursor: usize) {
        if cursor != self.cursor {
            let from = self.order.position_of(self.cursor).unwrap_or(0);
            let to = self.order.position_of(cursor).unwrap_or(0);
            self.travel = if to > from {
                Travel::Forward
            } else {
                Travel::Backward
            };
        }
    }
}
