use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use rune::Tx;

use super::State;
use crate::theme::size;

const RETAINED_VIEWPORTS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GridLayout {
    pub(crate) columns: usize,
    pub(crate) cell_width: f32,
    pub(crate) frame_height: f32,
    pub(crate) row_height: f32,
}

impl GridLayout {
    pub(crate) fn for_width(width: f32) -> Self {
        let inner = (width - 2.0 * size::SHEET_PAD).max(size::CELL_MIN);
        let columns = ((inner + size::GAP_X) / (size::CELL_MIN + size::GAP_X)) as usize;
        let gaps = (columns - 1) as f32 * size::GAP_X;
        let cell_width = ((inner - gaps) / columns as f32).floor();
        let frame_height = (cell_width * 3.0 / 4.0).round();
        Self {
            columns,
            cell_width,
            frame_height,
            row_height: frame_height + size::CAPTION_GAP + size::CAPTION + size::GAP_Y,
        }
    }
}

pub(crate) struct GridViewport {
    pub(crate) width: f32,
    pub(crate) scroll_offset: Rc<Cell<f32>>,
    pub(crate) visible_items: Range<usize>,
}

impl GridViewport {
    pub(super) fn new(width: f32) -> Self {
        Self {
            width,
            scroll_offset: Rc::default(),
            visible_items: 0..0,
        }
    }
}

impl State {
    pub(crate) fn grid_layout(&self) -> GridLayout {
        GridLayout::for_width(self.grid.width)
    }

    pub(crate) fn show_grid_rows(&mut self, rows: Range<usize>) {
        let columns = self.grid_layout().columns;
        let count = self.image_count();
        self.grid.visible_items =
            (rows.start * columns).min(count)..(rows.end * columns).min(count);
        let margin = self.grid.visible_items.len().max(columns * 4) * RETAINED_VIEWPORTS;
        self.thumbnails
            .retain_around(self.grid.visible_items.clone(), margin, &self.loader);
    }

    pub(crate) fn resize_grid(&mut self, width: f32, transaction: &mut Tx) {
        let columns_before = self.grid_layout().columns;
        self.grid.width = width;
        if self.grid_layout().columns != columns_before {
            transaction.instant();
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn reveal_cursor_in_grid(&self, transaction: &mut Tx) {
        transaction.scroll_into_view(grid_row_key(self.cursor / self.grid_layout().columns));
    }
}

pub(crate) fn grid_row_key(row: usize) -> String {
    format!("r{row}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_count_follows_the_width() {
        assert_eq!(GridLayout::for_width(868.0).columns, 5);
        assert_eq!(GridLayout::for_width(1600.0).columns, 9);
        assert_eq!(GridLayout::for_width(100.0).columns, 1);
    }
}
