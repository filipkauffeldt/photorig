use std::ops::Range;

use rune::Tx;

use super::{Browsing, GridLine, GridLines, Order, State, ZoomStep};
use crate::loader::{Loader, ThumbnailCache, thumbnail_edge_covering};
use crate::panels::{PanelEdge, Panels};
use crate::theme::size;
use crate::thumbnails_per_row::ThumbnailsPerRow;

pub(super) const RETAINED_VIEWPORTS: usize = 3;
const FIT_TOLERANCE: f32 = 0.01;
const SAME_SCROLL_OFFSET_SLACK: f32 = 0.5;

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

    pub(crate) fn thumbnail_edge(&self, display_scale: f32) -> u32 {
        thumbnail_edge_covering(self.cell_width * display_scale.max(1.0))
    }

    fn column_at(&self, x: f32) -> usize {
        let column = (x - self.side_margin) / (self.cell_width + size::GAP_X);
        (column.max(0.0) as usize).min(self.columns - 1)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PointerPosition {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl State {
    pub(crate) fn grid_layout(&self) -> GridLayout {
        let grid_width = self.browsing.grid().width();
        GridLayout::new(
            grid_width,
            width_beside_panels(grid_width, &self.window.panels),
            self.browsing.grid().thumbnails_per_row(),
        )
    }

    pub(crate) fn grid_lines(&self) -> GridLines {
        GridLines::new(
            self.grid_layout(),
            self.browsing.order().sections(),
            self.browsing.order().grid().len(),
        )
    }

    pub(crate) fn grid_thumbnail_edge(&self) -> u32 {
        self.grid_layout()
            .thumbnail_edge(self.window.display_scale())
    }

    pub(crate) fn show_grid_items(&mut self, items: Range<usize>) {
        let columns = self.grid_layout().columns;
        let positions = self.grid_lines().positions_on_items(items);
        self.browsing.show_grid_positions(positions.clone());
        let margin = positions.len().max(columns * 4) * RETAINED_VIEWPORTS;
        retain_thumbnails_in(
            &self.thumbnails,
            &self.loader,
            self.browsing.order().grid(),
            positions,
            margin,
        );
    }

    pub(super) fn forget_thumbnails_moved_out_of_view(&self, previous: &Order) {
        let visible = self.browsing.grid().visible_positions().clone();
        if visible.is_empty() || self.browsing.order().grid() == previous.grid() {
            return;
        }
        retain_thumbnails_in(
            &self.thumbnails,
            &self.loader,
            self.browsing.order().grid(),
            visible,
            0,
        );
    }

    pub(super) fn retain_thumbnails_around(&self, positions: Range<usize>, margin: usize) {
        retain_thumbnails_in(
            &self.thumbnails,
            &self.loader,
            self.browsing.order().visible(),
            positions,
            margin,
        );
    }

    pub(crate) fn resize_grid(&mut self, width: f32, height: f32, transaction: &mut Tx) {
        let columns_before = self.grid_layout().columns;
        self.browsing.resize_grid(width, height);
        if self.grid_layout().columns != columns_before {
            transaction.instant();
            self.reveal_cursor_in_grid(transaction);
        }
    }

    pub(crate) fn reveal_cursor_in_grid(&self, transaction: &mut Tx) {
        let cursor = self.browsing.cursor();
        if self.browsing.order().grid_position_of(cursor).is_some() {
            transaction.scroll_into_view(cell_key(cursor));
        }
    }

    pub(crate) fn step_thumbnail_size(&mut self, step: ZoomStep, transaction: &mut Tx) {
        let current = self.browsing.grid().thumbnails_per_row();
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
        if per_row == self.browsing.grid().thumbnails_per_row() {
            return;
        }
        let before = self.grid_layout();
        let lines_before = self.grid_lines();
        let anchor = scroll_anchor(&self.browsing, &lines_before, before, pointer);
        let cursor_was_in_view =
            cursor_is_in_view(&self.browsing, &lines_before, before.frame_height);
        self.browsing.set_thumbnails_per_row(per_row);
        self.save_thumbnails_per_row();
        let row_height = self.grid_layout().row_height;
        let lines = self.grid_lines();
        restore_scroll_anchor(
            &mut self.browsing,
            &lines,
            row_height,
            anchor,
            cursor_was_in_view,
            transaction,
        );
    }

    pub(super) fn place_to_keep_in_grid(&self) -> Option<PlaceInGrid> {
        place_to_keep(
            &self.browsing,
            &self.grid_lines(),
            self.grid_layout().frame_height,
        )
    }

    pub(super) fn keep_place_in_grid(&mut self, place: PlaceInGrid, transaction: &mut Tx) {
        let Some(position) = self.browsing.order().grid_position_of(place.index) else {
            return;
        };
        let lines = self.grid_lines();
        keep_position_at(
            &mut self.browsing,
            &lines,
            position,
            place.screen_y,
            transaction,
        );
    }

    pub(super) fn cursor_place_on_screen(&self) -> Option<PlaceInGrid> {
        place_of_cursor_on_screen(&self.browsing, &self.grid_lines())
    }
}

fn width_beside_panels(grid_width: f32, panels: &Panels) -> f32 {
    let mut width = grid_width;
    if !panels.sidebar {
        width -= panels.length_of(PanelEdge::Sidebar) - size::INSET;
    }
    if !panels.metadata {
        width -= panels.length_of(PanelEdge::Metadata) + size::HANDLE;
    }
    width
}

fn retain_thumbnails_in(
    thumbnails: &ThumbnailCache,
    loader: &Loader,
    shown: &[usize],
    positions: Range<usize>,
    margin: usize,
) {
    let kept = positions.start.saturating_sub(margin)
        ..positions.end.saturating_add(margin).min(shown.len());
    let focus = positions.start + positions.len() / 2;
    let mut nearest_first: Vec<usize> = kept.collect();
    nearest_first.sort_by_key(|position| position.abs_diff(focus));
    let indices: Vec<usize> = nearest_first
        .into_iter()
        .filter_map(|position| shown.get(position).copied())
        .collect();
    thumbnails.retain_only(&indices, loader);
}

fn scroll_anchor(
    browsing: &Browsing,
    lines: &GridLines,
    layout: GridLayout,
    pointer: Option<PointerPosition>,
) -> Anchor {
    let offset = browsing.grid().scroll_offset();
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
            let position = browsing
                .order()
                .grid_position_of(browsing.cursor())
                .unwrap_or(0);
            let top = lines.top_of_line(lines.line_of_position(position)) - offset;
            let lowest_top = (browsing.grid().height() - layout.row_height).max(0.0);
            Anchor {
                position,
                screen_y: top.clamp(0.0, lowest_top),
                depth_in_row: 0.0,
            }
        }
    }
}

fn restore_scroll_anchor(
    browsing: &mut Browsing,
    lines: &GridLines,
    row_height: f32,
    anchor: Anchor,
    keep_cursor_in_view: bool,
    transaction: &mut Tx,
) {
    let line = lines.line_of_position(anchor.position);
    let mut offset =
        lines.top_of_line(line) + anchor.depth_in_row * lines.height_of(line) - anchor.screen_y;
    if keep_cursor_in_view
        && let Some(position) = browsing.order().grid_position_of(browsing.cursor())
    {
        let top = lines.top_of_line(lines.line_of_position(position));
        let bottom = top + row_height;
        offset = offset.min(top).max(bottom - browsing.grid().height());
    }
    scroll_grid_to(browsing, lines, offset, transaction);
}

fn scroll_grid_to(browsing: &mut Browsing, lines: &GridLines, offset: f32, transaction: &mut Tx) {
    let furthest = (lines.bottom() - browsing.grid().height()).max(0.0);
    let offset = offset.clamp(0.0, furthest);
    browsing.scroll_grid_to(offset);
    transaction.scroll_to_instant("grid", 0.0, offset);
}

fn place_to_keep(browsing: &Browsing, lines: &GridLines, frame_height: f32) -> Option<PlaceInGrid> {
    let offset = browsing.grid().scroll_offset();
    let chose_the_cursor = !browsing.cursor_follows_the_first_photo();
    let index = match chose_the_cursor
        && cursor_is_in_view(browsing, lines, frame_height)
        && browsing.order().contains(browsing.cursor())
    {
        true => browsing.cursor(),
        false => first_photo_in_view(browsing, lines)?,
    };
    let position = browsing.order().grid_position_of(index)?;
    Some(PlaceInGrid {
        index,
        screen_y: lines.top_of_line(lines.line_of_position(position)) - offset,
    })
}

fn keep_position_at(
    browsing: &mut Browsing,
    lines: &GridLines,
    position: usize,
    screen_y: f32,
    transaction: &mut Tx,
) {
    let line = lines.line_of_position(position);
    let offset = lines.top_of_line(line) - screen_y;
    let photo = browsing.order().grid().get(position).copied();
    // Rune stops a wheel's glide for any scroll asked for, even one to where the grid already is.
    if (offset - browsing.grid().scroll_offset()).abs() < SAME_SCROLL_OFFSET_SLACK {
        // Left to itself, Rune follows the row above, which may just have been reordered.
        if let Some(index) = photo {
            transaction.keep_on_screen(cell_key(index));
        }
        return;
    }
    scroll_grid_to(browsing, lines, offset, transaction);
    if let Some(index) = photo
        && !browsing.order().sections().is_empty()
    {
        transaction.scroll_key_to(cell_key(index), screen_y);
    }
}

fn place_of_cursor_on_screen(browsing: &Browsing, lines: &GridLines) -> Option<PlaceInGrid> {
    let position = browsing.order().grid_position_of(browsing.cursor())?;
    let line = lines.line_of_position(position);
    let top = lines.top_of_line(line) - browsing.grid().scroll_offset();
    let lowest_top = (browsing.grid().height() - lines.height_of(line)).max(0.0);
    Some(PlaceInGrid {
        index: browsing.cursor(),
        screen_y: top.clamp(0.0, lowest_top),
    })
}

fn first_photo_in_view(browsing: &Browsing, lines: &GridLines) -> Option<usize> {
    let offset = browsing.grid().scroll_offset();
    let line = lines.line_at(offset);
    let first_line_in_view = match lines.top_of_line(line) < offset {
        true => line + 1,
        false => line,
    };
    let first_position = lines.positions_on(first_line_in_view..lines.count()).start;
    (browsing.order().grid().iter().skip(first_position).copied())
        .find(|&index| browsing.order().contains(index))
}

fn cursor_is_in_view(browsing: &Browsing, lines: &GridLines, frame_height: f32) -> bool {
    let Some(position) = browsing.order().grid_position_of(browsing.cursor()) else {
        return false;
    };
    let top = lines.top_of_line(lines.line_of_position(position)) - browsing.grid().scroll_offset();
    top + frame_height > 0.0 && top < browsing.grid().height()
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

pub(crate) fn cell_key(index: usize) -> String {
    format!("c{index}")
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
