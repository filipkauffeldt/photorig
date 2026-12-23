use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use super::Browsing;
use crate::thumbnails_per_row::ThumbnailsPerRow;

pub(crate) struct GridViewport {
    thumbnails_per_row: ThumbnailsPerRow,
    width: f32,
    height: f32,
    scroll_offset: Rc<Cell<f32>>,
    visible_positions: Range<usize>,
}

impl GridViewport {
    pub(super) fn new(width: f32) -> Self {
        Self {
            thumbnails_per_row: ThumbnailsPerRow::default(),
            width,
            height: 600.0,
            scroll_offset: Rc::default(),
            visible_positions: 0..0,
        }
    }

    pub(crate) fn thumbnails_per_row(&self) -> ThumbnailsPerRow {
        self.thumbnails_per_row
    }

    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    pub(crate) fn height(&self) -> f32 {
        self.height
    }

    pub(crate) fn visible_positions(&self) -> &Range<usize> {
        &self.visible_positions
    }

    pub(crate) fn scroll_offset(&self) -> f32 {
        self.scroll_offset.get()
    }

    pub(in crate::state) fn is_at_the_top(&self) -> bool {
        self.scroll_offset() <= 0.0
    }

    // The scroll container reports the user's scrolling to a callback that outlives this borrow.
    pub(crate) fn scroll_offset_reporter(&self) -> impl Fn(f32) + use<> {
        let scroll_offset = self.scroll_offset.clone();
        move |offset| scroll_offset.set(offset)
    }
}

impl Browsing {
    pub(crate) fn grid(&self) -> &GridViewport {
        &self.grid
    }

    pub(in crate::state) fn set_thumbnails_per_row(&mut self, per_row: ThumbnailsPerRow) {
        self.grid.thumbnails_per_row = per_row;
    }

    pub(in crate::state) fn resize_grid(&mut self, width: f32, height: f32) {
        self.grid.width = width;
        self.grid.height = height;
    }

    pub(in crate::state) fn show_grid_positions(&mut self, positions: Range<usize>) {
        self.grid.visible_positions = positions;
    }

    pub(in crate::state) fn scroll_grid_to(&mut self, offset: f32) {
        self.grid.scroll_offset.set(offset);
    }

    pub(super) fn show_the_top_of_the_grid(&mut self, photo_count: usize) {
        self.grid.scroll_offset.set(0.0);
        self.grid.visible_positions = 0..self.grid.visible_positions.len().min(photo_count);
    }
}
