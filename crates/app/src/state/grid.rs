use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use rune::Tx;

use super::{State, ZoomStep};
use crate::loader::thumbnail_edge_covering;
use crate::settings::ThumbnailsPerRow;
use crate::theme::size;

const FIT_TOLERANCE: f32 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GridLayout {
    pub(crate) columns: usize,
    pub(crate) cell_width: f32,
    pub(crate) frame_height: f32,
    pub(crate) row_height: f32,
    pub(crate) side_margin: f32,
}

impl GridLayout {
    pub(crate) fn new(width: f32, width_beside_panels: f32, per_row: ThumbnailsPerRow) -> Self {
        let inner = (width - 2.0 * size::SHEET_PAD).max(1.0);
        let reference = (width_beside_panels - 2.0 * size::SHEET_PAD).max(1.0);
        let gaps_in_reference = (per_row.count() - 1.0) * size::GAP_X;
        let cell_width = ((reference - gaps_in_reference) / per_row.count())
            .clamp(1.0, inner)
            .floor()
            .max(1.0);
        let fitting = (inner + size::GAP_X) / (cell_width + size::GAP_X);
        let columns = ((fitting + FIT_TOLERANCE) as usize).max(1);
        let used = columns as f32 * (cell_width + size::GAP_X) - size::GAP_X;
        let frame_height = (cell_width * 3.0 / 4.0).round();
        Self {
            columns,
            cell_width,
            frame_height,
            row_height: frame_height + size::CAPTION_GAP + size::CAPTION + size::GAP_Y,
            side_margin: size::SHEET_PAD + ((inner - used) / 2.0).max(0.0).floor(),
        }
    }

    fn column_at(&self, x: f32) -> usize {
        let column = (x - self.side_margin) / (self.cell_width + size::GAP_X);
        (column.max(0.0) as usize).min(self.columns - 1)
    }

    fn row_top(&self, row: usize) -> f32 {
        size::GRID_TOP + row as f32 * self.row_height
    }
}

pub(crate) struct GridViewport {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) display_scale: f32,
    pub(crate) scroll_offset: Rc<Cell<f32>>,
    pub(crate) visible_positions: Range<usize>,
}

impl GridViewport {
    pub(super) fn new(width: f32) -> Self {
        Self {
            width,
            height: 600.0,
            display_scale: 1.0,
            scroll_offset: Rc::default(),
            visible_positions: 0..0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PointerPosition {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl State {
    pub(crate) fn grid_layout(&self) -> GridLayout {
        GridLayout::new(
            self.grid.width,
            self.grid_width_beside_panels(),
            self.settings.general.thumbnails_per_row,
        )
    }

    pub(crate) fn grid_thumbnail_edge(&self) -> u32 {
        thumbnail_edge_covering(self.grid_layout().cell_width * self.grid.display_scale)
    }

    pub(crate) fn show_grid_rows(&mut self, rows: Range<usize>) {
        let columns = self.grid_layout().columns;
        let count = self.order.grid().len();
        self.grid.visible_positions =
            (rows.start * columns).min(count)..(rows.end * columns).min(count);
        let margin = self.grid.visible_positions.len().max(columns * 4)
            * crate::trial::retained_thumbnail_viewports();
        self.retain_grid_thumbnails_around(self.grid.visible_positions.clone(), margin);
    }

    fn retain_grid_thumbnails_around(&self, positions: Range<usize>, margin: usize) {
        self.retain_thumbnails_in(self.order.grid(), positions, margin);
    }

    pub(super) fn retain_thumbnails_around(&self, positions: Range<usize>, margin: usize) {
        self.retain_thumbnails_in(self.order.visible(), positions, margin);
    }

    fn retain_thumbnails_in(&self, shown: &[usize], positions: Range<usize>, margin: usize) {
        let kept = positions.start.saturating_sub(margin)
            ..positions.end.saturating_add(margin).min(shown.len());
        let focus = positions.start + positions.len() / 2;
        let mut nearest_first: Vec<usize> = kept.collect();
        nearest_first.sort_by_key(|position| position.abs_diff(focus));
        let indices: Vec<usize> = nearest_first
            .into_iter()
            .filter_map(|position| shown.get(position).copied())
            .collect();
        self.thumbnails.retain_only(&indices, &self.loader);
    }

    pub(crate) fn resize_grid(
        &mut self,
        width: f32,
        height: f32,
        display_scale: f32,
        transaction: &mut Tx,
    ) {
        let columns_before = self.grid_layout().columns;
        self.grid.width = width;
        self.grid.height = height;
        self.grid.display_scale = display_scale.max(1.0);
        if self.grid_layout().columns != columns_before {
            transaction.instant();
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn reveal_cursor_in_grid(&self, transaction: &mut Tx) {
        if let Some(position) = self.order.grid_position_of(self.cursor) {
            let layout = self.grid_layout();
            transaction.scroll_into_view(grid_row_key(position / layout.columns, layout));
        }
    }

    pub(crate) fn step_thumbnail_size(&mut self, step: ZoomStep, transaction: &mut Tx) {
        let current = self.settings.general.thumbnails_per_row;
        let per_row = match step {
            ZoomStep::In => current.one_fewer(),
            ZoomStep::Out => current.one_more(),
        };
        self.resize_thumbnails(per_row, None, transaction);
    }

    pub(crate) fn resize_thumbnails(
        &mut self,
        per_row: ThumbnailsPerRow,
        pointer: Option<PointerPosition>,
        transaction: &mut Tx,
    ) {
        if per_row == self.settings.general.thumbnails_per_row {
            return;
        }
        let before = self.grid_layout();
        let anchor = self.scroll_anchor(before, pointer);
        let cursor_was_in_view = self.cursor_is_in_view(before);
        self.settings.general.thumbnails_per_row = per_row;
        self.save_settings();
        self.restore_scroll_anchor(anchor, cursor_was_in_view, transaction);
    }

    fn scroll_anchor(&self, layout: GridLayout, pointer: Option<PointerPosition>) -> Anchor {
        let offset = self.grid.scroll_offset.get();
        match pointer {
            Some(pointer) => {
                let content_y = (offset + pointer.y - size::GRID_TOP).max(0.0);
                let row = (content_y / layout.row_height) as usize;
                let position = row * layout.columns + layout.column_at(pointer.x);
                Anchor {
                    position: position.min(self.order.grid().len().saturating_sub(1)),
                    screen_y: pointer.y,
                    depth_in_row: (content_y / layout.row_height).fract(),
                }
            }
            None => {
                let position = self.order.grid_position_of(self.cursor).unwrap_or(0);
                let top = layout.row_top(position / layout.columns) - offset;
                let lowest_top = (self.grid.height - layout.row_height).max(0.0);
                Anchor {
                    position,
                    screen_y: top.clamp(0.0, lowest_top),
                    depth_in_row: 0.0,
                }
            }
        }
    }

    fn restore_scroll_anchor(
        &mut self,
        anchor: Anchor,
        keep_cursor_in_view: bool,
        transaction: &mut Tx,
    ) {
        let layout = self.grid_layout();
        let row = anchor.position / layout.columns;
        let mut offset =
            layout.row_top(row) + anchor.depth_in_row * layout.row_height - anchor.screen_y;
        if keep_cursor_in_view && let Some(position) = self.order.grid_position_of(self.cursor) {
            let top = layout.row_top(position / layout.columns);
            let bottom = top + layout.row_height;
            offset = offset.min(top).max(bottom - self.grid.height);
        }
        self.scroll_grid_to(offset, layout, transaction);
    }

    fn scroll_grid_to(&mut self, offset: f32, layout: GridLayout, transaction: &mut Tx) {
        let rows = self.order.grid().len().div_ceil(layout.columns);
        let furthest = (layout.row_top(rows) - self.grid.height).max(0.0);
        let offset = offset.clamp(0.0, furthest);
        self.grid.scroll_offset.set(offset);
        transaction.scroll_to_instant("grid", 0.0, offset);
    }

    pub(super) fn place_to_keep_in_grid(&self) -> Option<PlaceInGrid> {
        let layout = self.grid_layout();
        let offset = self.grid.scroll_offset.get();
        let index = match self.cursor_is_in_view(layout) && self.order.contains(self.cursor) {
            true => self.cursor,
            false => self.first_photo_in_view(layout)?,
        };
        let position = self.order.grid_position_of(index)?;
        Some(PlaceInGrid {
            index,
            screen_y: layout.row_top(position / layout.columns) - offset,
        })
    }

    pub(super) fn keep_place_in_grid(&mut self, place: PlaceInGrid, transaction: &mut Tx) {
        let Some(position) = self.order.grid_position_of(place.index) else {
            return;
        };
        let layout = self.grid_layout();
        let offset = layout.row_top(position / layout.columns) - place.screen_y;
        self.scroll_grid_to(offset, layout, transaction);
    }

    pub(super) fn cursor_place_on_screen(&self) -> Option<PlaceInGrid> {
        let layout = self.grid_layout();
        let position = self.order.grid_position_of(self.cursor)?;
        let top = layout.row_top(position / layout.columns) - self.grid.scroll_offset.get();
        let lowest_top = (self.grid.height - layout.row_height).max(0.0);
        Some(PlaceInGrid {
            index: self.cursor,
            screen_y: top.clamp(0.0, lowest_top),
        })
    }

    fn first_photo_in_view(&self, layout: GridLayout) -> Option<usize> {
        let offset = self.grid.scroll_offset.get();
        let hidden_rows = ((offset - size::GRID_TOP) / layout.row_height)
            .ceil()
            .max(0.0);
        self.order
            .grid()
            .iter()
            .skip(hidden_rows as usize * layout.columns)
            .copied()
            .find(|&index| self.order.contains(index))
    }

    fn cursor_is_in_view(&self, layout: GridLayout) -> bool {
        let Some(position) = self.order.grid_position_of(self.cursor) else {
            return false;
        };
        let top = layout.row_top(position / layout.columns) - self.grid.scroll_offset.get();
        top + layout.frame_height > 0.0 && top < self.grid.height
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PlaceInGrid {
    pub(super) index: usize,
    pub(super) screen_y: f32,
}

impl PlaceInGrid {
    pub(super) fn taken_by(self, index: usize) -> Self {
        Self { index, ..self }
    }
}

#[derive(Debug, Clone, Copy)]
struct Anchor {
    position: usize,
    screen_y: f32,
    depth_in_row: f32,
}

// The row height is part of the key: Rune remembers a measured height per virtual row key.
pub(crate) fn grid_row_key(row: usize, layout: GridLayout) -> String {
    format!("r{row}-{}", layout.row_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(width: f32, beside_panels: f32, per_row: f32) -> usize {
        GridLayout::new(width, beside_panels, ThumbnailsPerRow::new(per_row)).columns
    }

    #[test]
    fn shows_the_chosen_number_per_row_beside_the_panels() {
        for per_row in 2..=6 {
            assert_eq!(columns(868.0, 868.0, per_row as f32), per_row);
            assert_eq!(columns(1600.0, 1600.0, per_row as f32), per_row);
        }
    }

    #[test]
    fn keeps_the_thumbnail_size_and_adds_columns_when_the_grid_widens() {
        let beside = GridLayout::new(868.0, 868.0, ThumbnailsPerRow::default());
        let wide = GridLayout::new(1424.0, 868.0, ThumbnailsPerRow::default());

        assert_eq!(wide.cell_width, beside.cell_width);
        assert!(wide.columns > beside.columns);
    }

    #[test]
    fn never_has_fewer_than_one_column() {
        assert_eq!(columns(10.0, 10.0, 6.0), 1);
    }
}
