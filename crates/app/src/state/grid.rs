use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use rune::Tx;

use super::{GridLine, GridLines, Order, State, ZoomStep};
use crate::loader::thumbnail_edge_covering;
use crate::settings::ThumbnailsPerRow;
use crate::theme::size;

const RETAINED_VIEWPORTS: usize = 3;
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
            self.browsing.grid.width,
            self.grid_width_beside_panels(),
            self.settings.general.thumbnails_per_row,
        )
    }

    pub(crate) fn grid_lines(&self) -> GridLines {
        GridLines::new(
            self.grid_layout(),
            self.browsing.order.sections(),
            self.browsing.order.grid().len(),
        )
    }

    pub(crate) fn grid_thumbnail_edge(&self) -> u32 {
        thumbnail_edge_covering(self.grid_layout().cell_width * self.browsing.grid.display_scale)
    }

    pub(crate) fn show_grid_rows(&mut self, lines: Range<usize>) {
        let columns = self.grid_layout().columns;
        self.browsing.grid.visible_positions = self.grid_lines().positions_on(lines);
        let margin =
            self.browsing.grid.visible_positions.len().max(columns * 4) * RETAINED_VIEWPORTS;
        self.retain_grid_thumbnails_around(self.browsing.grid.visible_positions.clone(), margin);
    }

    pub(super) fn same_span_from_the_top(&self, photo_count: usize) -> Range<usize> {
        0..self.browsing.grid.visible_positions.len().min(photo_count)
    }

    pub(super) fn forget_thumbnails_moved_out_of_view(&self, previous: &Order) {
        let visible = self.browsing.grid.visible_positions.clone();
        if visible.is_empty() || self.browsing.order.grid() == previous.grid() {
            return;
        }
        self.retain_grid_thumbnails_around(visible, 0);
    }

    fn retain_grid_thumbnails_around(&self, positions: Range<usize>, margin: usize) {
        self.retain_thumbnails_in(self.browsing.order.grid(), positions, margin);
    }

    pub(super) fn retain_thumbnails_around(&self, positions: Range<usize>, margin: usize) {
        self.retain_thumbnails_in(self.browsing.order.visible(), positions, margin);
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
        self.browsing.grid.width = width;
        self.browsing.grid.height = height;
        self.browsing.grid.display_scale = display_scale.max(1.0);
        if self.grid_layout().columns != columns_before {
            transaction.instant();
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn reveal_cursor_in_grid(&self, transaction: &mut Tx) {
        if let Some(position) = self.browsing.order.grid_position_of(self.browsing.cursor) {
            let lines = self.grid_lines();
            let line = lines.line_of_position(position);
            transaction.scroll_into_view(grid_line_key(&lines, line));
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
        let cursor_was_in_view = self.cursor_is_in_view(&self.grid_lines());
        self.settings.general.thumbnails_per_row = per_row;
        self.save_settings();
        self.restore_scroll_anchor(anchor, cursor_was_in_view, transaction);
    }

    fn scroll_anchor(&self, layout: GridLayout, pointer: Option<PointerPosition>) -> Anchor {
        let offset = self.browsing.grid.scroll_offset.get();
        let lines = self.grid_lines();
        match pointer {
            Some(pointer) => {
                let content_y = (offset + pointer.y).max(size::GRID_TOP);
                let line = lines.line_at(content_y);
                match lines.line(line) {
                    Some(GridLine::Heading { .. }) => Anchor {
                        position: lines.positions_on(line..line + 2).start,
                        screen_y: lines.top_of_line(line + 1) - offset,
                        depth_in_row: 0.0,
                    },
                    Some(GridLine::Photos { .. }) | None => {
                        let on_the_line = lines.positions_on(line..line + 1);
                        let position = on_the_line.start + layout.column_at(pointer.x);
                        let depth = (content_y - lines.top_of_line(line)) / layout.row_height;
                        Anchor {
                            position: position.min(on_the_line.end.max(1) - 1),
                            screen_y: pointer.y,
                            depth_in_row: depth.clamp(0.0, 1.0),
                        }
                    }
                }
            }
            None => {
                let position = self
                    .browsing
                    .order
                    .grid_position_of(self.browsing.cursor)
                    .unwrap_or(0);
                let top = lines.top_of_line(lines.line_of_position(position)) - offset;
                let lowest_top = (self.browsing.grid.height - layout.row_height).max(0.0);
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
        let lines = self.grid_lines();
        let line = lines.line_of_position(anchor.position);
        let mut offset =
            lines.top_of_line(line) + anchor.depth_in_row * lines.height_of(line) - anchor.screen_y;
        if keep_cursor_in_view
            && let Some(position) = self.browsing.order.grid_position_of(self.browsing.cursor)
        {
            let top = lines.top_of_line(lines.line_of_position(position));
            let bottom = top + self.grid_layout().row_height;
            offset = offset.min(top).max(bottom - self.browsing.grid.height);
        }
        self.scroll_grid_to(offset, &lines, transaction);
    }

    fn scroll_grid_to(&mut self, offset: f32, lines: &GridLines, transaction: &mut Tx) {
        let furthest = (lines.bottom() - self.browsing.grid.height).max(0.0);
        let offset = offset.clamp(0.0, furthest);
        self.browsing.grid.scroll_offset.set(offset);
        transaction.scroll_to_instant("grid", 0.0, offset);
    }

    pub(super) fn place_to_keep_in_grid(&self) -> Option<PlaceInGrid> {
        let lines = self.grid_lines();
        let offset = self.browsing.grid.scroll_offset.get();
        let index = match self.cursor_is_in_view(&lines)
            && self.browsing.order.contains(self.browsing.cursor)
        {
            true => self.browsing.cursor,
            false => self.first_photo_in_view(&lines)?,
        };
        let position = self.browsing.order.grid_position_of(index)?;
        Some(PlaceInGrid {
            index,
            screen_y: lines.top_of_line(lines.line_of_position(position)) - offset,
        })
    }

    pub(super) fn keep_place_in_grid(&mut self, place: PlaceInGrid, transaction: &mut Tx) {
        let Some(position) = self.browsing.order.grid_position_of(place.index) else {
            return;
        };
        let lines = self.grid_lines();
        let line = lines.line_of_position(position);
        let offset = lines.top_of_line(line) - place.screen_y;
        self.scroll_grid_to(offset, &lines, transaction);
        if !self.browsing.order.sections().is_empty() {
            transaction.scroll_key_to(grid_line_key(&lines, line), place.screen_y);
        }
    }

    pub(super) fn cursor_place_on_screen(&self) -> Option<PlaceInGrid> {
        let lines = self.grid_lines();
        let position = self.browsing.order.grid_position_of(self.browsing.cursor)?;
        let line = lines.line_of_position(position);
        let top = lines.top_of_line(line) - self.browsing.grid.scroll_offset.get();
        let lowest_top = (self.browsing.grid.height - lines.height_of(line)).max(0.0);
        Some(PlaceInGrid {
            index: self.browsing.cursor,
            screen_y: top.clamp(0.0, lowest_top),
        })
    }

    fn first_photo_in_view(&self, lines: &GridLines) -> Option<usize> {
        let offset = self.browsing.grid.scroll_offset.get();
        let line = lines.line_at(offset);
        let first_line_in_view = match lines.top_of_line(line) < offset {
            true => line + 1,
            false => line,
        };
        let first_position = lines.positions_on(first_line_in_view..lines.count()).start;
        (self
            .browsing
            .order
            .grid()
            .iter()
            .skip(first_position)
            .copied())
        .find(|&index| self.browsing.order.contains(index))
    }

    fn cursor_is_in_view(&self, lines: &GridLines) -> bool {
        let Some(position) = self.browsing.order.grid_position_of(self.browsing.cursor) else {
            return false;
        };
        let top = lines.top_of_line(lines.line_of_position(position))
            - self.browsing.grid.scroll_offset.get();
        top + self.grid_layout().frame_height > 0.0 && top < self.browsing.grid.height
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

pub(crate) fn grid_line_key(lines: &GridLines, line: usize) -> String {
    match lines.line(line) {
        Some(GridLine::Heading { folder, .. }) => format!("g{line}-{folder}"),
        Some(GridLine::Photos { .. }) | None => {
            format!("r{line}-{}", lines.height_of(line))
        }
    }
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
