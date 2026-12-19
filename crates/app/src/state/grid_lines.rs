use std::ops::Range;

use super::{GridLayout, GridSection};
use crate::theme::size;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum GridLine {
    Heading { folder: usize, photo_count: usize },
    Photos { positions: Range<usize> },
}

#[derive(Debug, Clone)]
struct LinedSection {
    folder: usize,
    first_line: usize,
    first_item: usize,
    has_heading: bool,
    positions: Range<usize>,
    rows: usize,
    top: f32,
}

impl LinedSection {
    fn line_count(&self) -> usize {
        usize::from(self.has_heading) + self.rows
    }

    fn heading_height(&self) -> f32 {
        match self.has_heading {
            true => size::GROUP_HEADING,
            false => 0.0,
        }
    }

    fn first_row_line(&self) -> usize {
        self.first_line + usize::from(self.has_heading)
    }

    fn first_tile_item(&self) -> usize {
        self.first_item + usize::from(self.has_heading)
    }

    fn positions_among(&self, items: &Range<usize>) -> Option<Range<usize>> {
        let first_tile = self.first_tile_item();
        let start = items.start.max(first_tile);
        let end = items.end.min(first_tile + self.positions.len());
        (start < end).then(|| {
            self.positions.start + start - first_tile..self.positions.start + end - first_tile
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GridLines {
    sections: Vec<LinedSection>,
    columns: usize,
    row_height: f32,
}

impl GridLines {
    pub(crate) fn new(layout: GridLayout, sections: &[GridSection], photo_count: usize) -> Self {
        let whole_grid = [GridSection {
            folder: 0,
            positions: 0..photo_count,
        }];
        let has_headings = !sections.is_empty();
        let sections = match has_headings {
            true => sections,
            false => &whole_grid,
        };
        let mut lined = Vec::with_capacity(sections.len());
        let (mut first_line, mut first_item, mut top) = (0, 0, size::GRID_TOP);
        for section in sections {
            let section = LinedSection {
                folder: section.folder,
                first_line,
                first_item,
                has_heading: has_headings,
                positions: section.positions.clone(),
                rows: section.positions.len().div_ceil(layout.columns),
                top,
            };
            first_line += section.line_count();
            first_item += usize::from(has_headings) + section.positions.len();
            top += section.heading_height() + section.rows as f32 * layout.row_height;
            lined.push(section);
        }
        Self {
            sections: lined,
            columns: layout.columns,
            row_height: layout.row_height,
        }
    }

    pub(crate) fn count(&self) -> usize {
        (self.sections.last()).map_or(0, |last| last.first_line + last.line_count())
    }

    pub(crate) fn bottom(&self) -> f32 {
        self.sections.last().map_or(size::GRID_TOP, |last| {
            last.top + last.heading_height() + last.rows as f32 * self.row_height
        })
    }

    pub(crate) fn line(&self, line: usize) -> Option<GridLine> {
        let section = self.section_with_line(line)?;
        if section.has_heading && line == section.first_line {
            return Some(GridLine::Heading {
                folder: section.folder,
                photo_count: section.positions.len(),
            });
        }
        let row = line - section.first_row_line();
        let start = section.positions.start + row * self.columns;
        Some(GridLine::Photos {
            positions: start..(start + self.columns).min(section.positions.end),
        })
    }

    pub(crate) fn height_of(&self, line: usize) -> f32 {
        match self.line(line) {
            Some(GridLine::Heading { .. }) => size::GROUP_HEADING,
            Some(GridLine::Photos { .. }) | None => self.row_height,
        }
    }

    pub(crate) fn line_of_position(&self, position: usize) -> usize {
        let Some(section) =
            (self.sections.iter()).find(|section| section.positions.contains(&position))
        else {
            return self.count().saturating_sub(1);
        };
        section.first_row_line() + (position - section.positions.start) / self.columns
    }

    pub(crate) fn top_of_line(&self, line: usize) -> f32 {
        let Some(section) = self.section_with_line(line) else {
            return self.bottom();
        };
        let rows_above = line.saturating_sub(section.first_row_line());
        let heading_above = match line == section.first_line {
            true => 0.0,
            false => section.heading_height(),
        };
        section.top + heading_above + rows_above as f32 * self.row_height
    }

    pub(crate) fn line_at(&self, content_y: f32) -> usize {
        let section_index = (self
            .sections
            .partition_point(|section| section.top <= content_y))
        .saturating_sub(1);
        let Some(section) = self.sections.get(section_index) else {
            return 0;
        };
        let below_the_heading = content_y - section.top - section.heading_height();
        if below_the_heading < 0.0 {
            return section.first_line;
        }
        let row =
            ((below_the_heading / self.row_height) as usize).min(section.rows.saturating_sub(1));
        section.first_row_line() + row
    }

    pub(crate) fn positions_on(&self, lines: Range<usize>) -> Range<usize> {
        let positions = || {
            lines.clone().filter_map(|line| match self.line(line)? {
                GridLine::Photos { positions } => Some(positions),
                GridLine::Heading { .. } => None,
            })
        };
        let start = positions().next().map_or(0, |first| first.start);
        let end = positions().next_back().map_or(start, |last| last.end);
        start..end
    }

    pub(crate) fn positions_on_items(&self, items: Range<usize>) -> Range<usize> {
        let shown: Vec<Range<usize>> = (self.sections.iter())
            .filter_map(|section| section.positions_among(&items))
            .collect();
        let start = shown.first().map_or(0, |first| first.start);
        let end = shown.last().map_or(start, |last| last.end);
        start..end
    }

    fn section_with_line(&self, line: usize) -> Option<&LinedSection> {
        let index = self
            .sections
            .partition_point(|section| section.first_line <= line);
        let section = self.sections.get(index.checked_sub(1)?)?;
        (line < section.first_line + section.line_count()).then_some(section)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> GridLayout {
        GridLayout {
            columns: 2,
            cell_width: 100.0,
            frame_height: 75.0,
            row_height: 100.0,
            side_margin: 0.0,
        }
    }

    fn two_folders() -> GridLines {
        let sections = [
            GridSection {
                folder: 0,
                positions: 0..3,
            },
            GridSection {
                folder: 1,
                positions: 3..4,
            },
        ];
        GridLines::new(layout(), &sections, 4)
    }

    #[test]
    fn one_folder_has_only_rows_of_photos() {
        let lines = GridLines::new(layout(), &[], 5);

        assert_eq!(lines.count(), 3);
        assert_eq!(lines.line(2), Some(GridLine::Photos { positions: 4..5 }));
        assert_eq!(lines.top_of_line(1), size::GRID_TOP + 100.0);
        assert_eq!(lines.line_of_position(3), 1);
    }

    #[test]
    fn each_folder_section_starts_with_a_heading_and_a_new_row() {
        let lines = two_folders();

        assert_eq!(lines.count(), 5);
        assert_eq!(
            lines.line(0),
            Some(GridLine::Heading {
                folder: 0,
                photo_count: 3
            })
        );
        assert_eq!(lines.line(2), Some(GridLine::Photos { positions: 2..3 }));
        assert_eq!(
            lines.line(3),
            Some(GridLine::Heading {
                folder: 1,
                photo_count: 1
            })
        );
        assert_eq!(lines.line_of_position(3), 4);
    }

    #[test]
    fn tops_add_up_headings_and_rows_and_map_back_to_lines() {
        let lines = two_folders();
        let heading = size::GROUP_HEADING;

        assert_eq!(lines.top_of_line(1), size::GRID_TOP + heading);
        assert_eq!(lines.top_of_line(3), size::GRID_TOP + heading + 200.0);
        assert_eq!(lines.top_of_line(4), size::GRID_TOP + 2.0 * heading + 200.0);
        assert_eq!(lines.bottom(), size::GRID_TOP + 2.0 * heading + 300.0);
        for line in 0..lines.count() {
            assert_eq!(lines.line_at(lines.top_of_line(line) + 1.0), line);
        }
    }

    #[test]
    fn the_photos_among_a_run_of_grid_items_skip_the_headings() {
        let lines = two_folders();

        assert_eq!(lines.positions_on_items(0..2), 0..1);
        assert_eq!(lines.positions_on_items(2..6), 1..4);
        assert_eq!(lines.positions_on_items(0..1), 0..0);
        assert_eq!(
            GridLines::new(layout(), &[], 5).positions_on_items(1..4),
            1..4
        );
    }

    #[test]
    fn the_photos_on_a_run_of_lines_skip_the_headings() {
        let lines = two_folders();

        assert_eq!(lines.positions_on(0..2), 0..2);
        assert_eq!(lines.positions_on(2..5), 2..4);
    }
}
