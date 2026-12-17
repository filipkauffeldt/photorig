use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use super::Browsing;

pub(crate) struct GridViewport {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) display_scale: f32,
    pub(crate) scroll_offset: Rc<Cell<f32>>,
    pub(crate) visible_positions: Range<usize>,
}

impl GridViewport {
    pub(in crate::state) fn new(width: f32) -> Self {
        Self {
            width,
            height: 600.0,
            display_scale: 1.0,
            scroll_offset: Rc::default(),
            visible_positions: 0..0,
        }
    }
}

impl Browsing {
    pub(in crate::state) fn same_span_from_the_top(&self, photo_count: usize) -> Range<usize> {
        0..self.grid.visible_positions.len().min(photo_count)
    }
}
