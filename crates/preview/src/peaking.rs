use crate::LumaImage;

// Smaller luma steps are mostly sensor noise, which is as narrow as any edge.
const MIN_EDGE_CONTRAST: u8 = 40;
// How much of an edge's contrast lies within the two pixels around its middle: about 95 % for a
// Gaussian blur of half a pixel, 70 % for one pixel, 45 % for two. Out-of-focus highlights on
// Z 6 samples still lit up at 75 %.
const MIN_PERCENT_OF_CONTRAST: u32 = 80;
// The step along one axis of an edge at 45 degrees is 1/√2 of its whole step.
const SMALLEST_AXIS_STEP: u8 =
    (MIN_EDGE_CONTRAST as u32 * MIN_PERCENT_OF_CONTRAST * 70 / 10_000) as u8;
const REACH: usize = 3;
const BORDER: usize = REACH + 1;
const ROWS_HELD: usize = 2 * REACH + 1;
// A lone marked pixel among nine or more is far more often noise than an edge, which runs on. A
// cell of four is too small for that: an edge at a slant often has only one pixel in it.
const MARKS_THAT_SHOW_A_SHRUNK_CELL: u8 = 2;

/// Where a picture is in focus, for the picture shown at `shown_size`: one entry per shown pixel.
/// An edge is judged by how much of its own contrast it covers in two pixels, never against the
/// rest of the picture, so marks compare between photos. Edges are marked one pixel wide.
pub fn sharp_edges(picture: &LumaImage, shown_size: (u32, u32)) -> Vec<bool> {
    let mut marks = ShrunkMarks::new((picture.width, picture.height), shown_size);
    let (width, height) = (picture.width as usize, picture.height as usize);
    if width > 2 * BORDER && height > 2 * BORDER {
        let mut rows = EdgeRows::around_the_first_row(picture);
        for row in BORDER..height - BORDER {
            for column in BORDER..width - BORDER {
                if rows.is_sharp_at(column) {
                    marks.add(column, row);
                }
            }
            rows.move_down();
        }
    }
    marks.into_mask()
}

// Averaging along an edge, never across it, quiets noise without widening the edge.
fn smoothed(before: u8, middle: u8, after: u8) -> u8 {
    ((u16::from(before) + 2 * u16::from(middle) + u16::from(after) + 2) / 4) as u8
}

/// The rows needed to judge the edges of one row, held so no second full-size plane is.
struct EdgeRows<'a> {
    luma: &'a [u8],
    width: usize,
    row: usize,
    smoothed_downwards: Vec<u8>,
    steps_across: Vec<u8>,
    smoothed_across: [Vec<u8>; ROWS_HELD],
    steps_down_above: Vec<u8>,
    steps_down: Vec<u8>,
    steps_down_below: Vec<u8>,
}

impl<'a> EdgeRows<'a> {
    fn around_the_first_row(picture: &'a LumaImage) -> Self {
        let width = picture.width as usize;
        let empty_row = || vec![0; width];
        let mut rows = Self {
            luma: &picture.pixels,
            width,
            row: BORDER,
            smoothed_downwards: empty_row(),
            steps_across: empty_row(),
            smoothed_across: std::array::from_fn(|_| empty_row()),
            steps_down_above: empty_row(),
            steps_down: empty_row(),
            steps_down_below: empty_row(),
        };
        for row in BORDER - REACH..=BORDER + REACH {
            rows.smooth_across(row);
        }
        rows.steps_down_above = rows.steps_down_at(BORDER - 1, empty_row());
        rows.steps_down = rows.steps_down_at(BORDER, empty_row());
        rows.steps_down_below = rows.steps_down_at(BORDER + 1, empty_row());
        rows.measure_steps_across();
        rows
    }

    fn move_down(&mut self) {
        self.row += 1;
        let lowest_row = self.row + REACH;
        if lowest_row < self.luma.len() / self.width {
            self.smooth_across(lowest_row);
        }
        std::mem::swap(&mut self.steps_down_above, &mut self.steps_down);
        std::mem::swap(&mut self.steps_down, &mut self.steps_down_below);
        let reused = std::mem::take(&mut self.steps_down_below);
        self.steps_down_below = self.steps_down_at(self.row + 1, reused);
        self.measure_steps_across();
    }

    fn smooth_across(&mut self, row: usize) {
        let line = &self.luma[row * self.width..(row + 1) * self.width];
        let smoothed_line = &mut self.smoothed_across[row % ROWS_HELD];
        for (((out, &left), &middle), &right) in smoothed_line[1..self.width - 1]
            .iter_mut()
            .zip(line)
            .zip(&line[1..])
            .zip(&line[2..])
        {
            *out = smoothed(left, middle, right);
        }
    }

    fn steps_down_at(&self, row: usize, mut steps: Vec<u8>) -> Vec<u8> {
        let above = &self.smoothed_across[(row - 1) % ROWS_HELD];
        let below = &self.smoothed_across[(row + 1) % ROWS_HELD];
        for ((step, &above), &below) in steps.iter_mut().zip(above).zip(below) {
            *step = above.abs_diff(below);
        }
        steps
    }

    fn measure_steps_across(&mut self) {
        let width = self.width;
        let line = |row: usize| &self.luma[row * width..(row + 1) * width];
        for (((out, &above), &middle), &below) in self
            .smoothed_downwards
            .iter_mut()
            .zip(line(self.row - 1))
            .zip(line(self.row))
            .zip(line(self.row + 1))
        {
            *out = smoothed(above, middle, below);
        }
        for ((step, &left), &right) in self.steps_across[1..width - 1]
            .iter_mut()
            .zip(&self.smoothed_downwards)
            .zip(&self.smoothed_downwards[2..])
        {
            *step = left.abs_diff(right);
        }
    }

    fn is_sharp_at(&self, column: usize) -> bool {
        let across = self.steps_across[column];
        let down = self.steps_down[column];
        if across.max(down) < SMALLEST_AXIS_STEP {
            return false;
        }
        let (is_the_peak_of_its_edge, contrast) = match across >= down {
            true => (
                self.steps_across[column - 1] <= across && across > self.steps_across[column + 1],
                contrast_of(
                    self.smoothed_downwards[column - REACH..=column + REACH]
                        .iter()
                        .copied(),
                ),
            ),
            false => (
                self.steps_down_above[column] <= down && down > self.steps_down_below[column],
                contrast_of(
                    (self.row - REACH..=self.row + REACH)
                        .map(|row| self.smoothed_across[row % ROWS_HELD][column]),
                ),
            ),
        };
        is_the_peak_of_its_edge && is_narrow([across, down], contrast)
    }
}

fn contrast_of(across_the_edge: impl Iterator<Item = u8>) -> u8 {
    let (darkest, lightest) = across_the_edge
        .fold((u8::MAX, u8::MIN), |(darkest, lightest), value| {
            (darkest.min(value), lightest.max(value))
        });
    lightest - darkest
}

fn is_narrow([across, down]: [u8; 2], contrast: u8) -> bool {
    let step_squared = u32::from(across).pow(2) + u32::from(down).pow(2);
    contrast >= MIN_EDGE_CONTRAST
        && step_squared * 100 * 100 >= (u32::from(contrast) * MIN_PERCENT_OF_CONTRAST).pow(2)
}

struct ShrunkMarks {
    size: (usize, usize),
    shown_size: (usize, usize),
    marks_in_each_cell: Vec<u8>,
}

impl ShrunkMarks {
    fn new((width, height): (u32, u32), (shown_width, shown_height): (u32, u32)) -> Self {
        debug_assert!(shown_width <= width && shown_height <= height);
        let shown_size = (shown_width as usize, shown_height as usize);
        Self {
            size: (width as usize, height as usize),
            shown_size,
            marks_in_each_cell: vec![0; shown_size.0 * shown_size.1],
        }
    }

    fn add(&mut self, column: usize, row: usize) {
        let shown_column = column * self.shown_size.0 / self.size.0;
        let shown_row = row * self.shown_size.1 / self.size.1;
        let cell = &mut self.marks_in_each_cell[shown_row * self.shown_size.0 + shown_column];
        *cell = cell.saturating_add(1);
    }

    fn into_mask(self) -> Vec<bool> {
        let every_cell_holds_nine_pixels =
            self.size.0 >= 3 * self.shown_size.0 && self.size.1 >= 3 * self.shown_size.1;
        let least = match every_cell_holds_nine_pixels {
            true => MARKS_THAT_SHOW_A_SHRUNK_CELL,
            false => 1,
        };
        (self.marks_in_each_cell.into_iter())
            .map(|marks| marks >= least)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: u32 = 48;

    fn picture(luma_at: impl Fn(u32, u32) -> u8) -> LumaImage {
        LumaImage {
            width: SIDE,
            height: SIDE,
            pixels: (0..SIDE * SIDE)
                .map(|at| luma_at(at % SIDE, at / SIDE))
                .collect(),
        }
    }

    fn step(dark: u8, light: u8, is_light: impl Fn(u32, u32) -> bool) -> LumaImage {
        picture(|column, row| match is_light(column, row) {
            true => light,
            false => dark,
        })
    }

    fn upright_edge(dark: u8, light: u8) -> LumaImage {
        step(dark, light, |column, _| column >= SIDE / 2)
    }

    // Each pass adds half a pixel squared of variance: five passes are a blur of about 1.6 px.
    fn blurred(sharp: LumaImage, passes: u32) -> LumaImage {
        (0..passes).fold(sharp, |soft, _| {
            let pass = |source: &LumaImage, across: u32, down: u32| {
                picture(|column, row| {
                    let at = |column: u32, row: u32| {
                        source.pixels[(row.min(SIDE - 1) * SIDE + column.min(SIDE - 1)) as usize]
                    };
                    smoothed(
                        at(column.saturating_sub(across), row.saturating_sub(down)),
                        at(column, row),
                        at(column + across, row + down),
                    )
                })
            };
            pass(&pass(&soft, 1, 0), 0, 1)
        })
    }

    fn grain(spread: u8) -> LumaImage {
        let mut state = 0x9e37_79b9_u32;
        let grey: Vec<u8> = (0..SIDE * SIDE)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                128 - spread + (state % (2 * u32::from(spread) + 1)) as u8
            })
            .collect();
        picture(|column, row| grey[(row * SIDE + column) as usize])
    }

    fn marked(picture: &LumaImage) -> usize {
        let mask = sharp_edges(picture, (picture.width, picture.height));
        mask.into_iter().filter(|&marked| marked).count()
    }

    #[test]
    fn marks_sharp_edges_and_nothing_that_is_soft_faint_or_flat() {
        let cases = [
            ("a sharp edge", upright_edge(40, 220), true),
            (
                "the same edge blurred",
                blurred(upright_edge(40, 220), 5),
                false,
            ),
            (
                "a blurred edge of the highest contrast",
                blurred(upright_edge(0, 255), 5),
                false,
            ),
            ("a sharp edge of low contrast", upright_edge(100, 148), true),
            ("a step as faint as noise", upright_edge(100, 130), false),
            ("grain", grain(12), false),
            ("a flat area", picture(|_, _| 128), false),
        ];

        for (name, picture, is_marked) in cases {
            assert_eq!(marked(&picture) > 0, is_marked, "{name}");
        }
    }

    #[test]
    fn marks_an_edge_one_pixel_wide_at_any_angle() {
        let judged_side = (SIDE as usize) - 2 * BORDER;
        type IsLight = fn(u32, u32) -> bool;
        let edges: [(&str, IsLight); 4] = [
            ("upright", |column, _| column >= SIDE / 2),
            ("level", |_, row| row >= SIDE / 2),
            ("diagonal", |column, row| column + row >= SIDE),
            ("slanted", |column, row| 2 * column + row >= SIDE * 3 / 2),
        ];

        for (name, is_light) in edges {
            let marks = marked(&step(40, 220, is_light));

            assert!(
                (judged_side / 2..=judged_side * 3 / 2).contains(&marks),
                "{name}: {marks} marks"
            );
            assert_eq!(marked(&blurred(step(40, 220, is_light), 5)), 0, "{name}");
        }
    }

    #[test]
    fn a_picture_shown_smaller_keeps_its_edges_one_cell_wide() {
        let shown = SIDE / 3;

        let mask = sharp_edges(&upright_edge(40, 220), (shown, shown));

        let marked_columns: std::collections::BTreeSet<u32> = (mask.iter().enumerate())
            .filter(|&(_, &marked)| marked)
            .map(|(at, _)| at as u32 % shown)
            .collect();
        assert_eq!(Vec::from_iter(marked_columns), [8]);
    }

    #[test]
    fn a_lone_mark_is_dropped_only_where_every_shown_pixel_covers_nine() {
        let shown_marks = |shown_side: u32| {
            let mut marks = ShrunkMarks::new((9, 9), (shown_side, shown_side));
            for (column, row) in [(0, 0), (7, 7), (8, 7)] {
                marks.add(column, row);
            }
            marks
                .into_mask()
                .into_iter()
                .filter(|&marked| marked)
                .count()
        };

        assert_eq!(shown_marks(9), 3);
        assert_eq!(shown_marks(4), 2);
        assert_eq!(shown_marks(3), 1);
    }
}
