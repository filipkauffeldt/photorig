use crate::decode::reject_oversized_image;
use crate::{Error, Result};

// The widest a PSB can be (Adobe Photoshop File Formats Specification, "File Header").
const MAX_SOURCE_EDGE: usize = 300_000;
// Bounds the time a small file claiming an enormous picture can take.
const MAX_SOURCE_PIXELS: u64 = 2_000_000_000;

/// How a picture is brought down while it is read: each square of `factor` by `factor` source
/// pixels becomes their average.
#[derive(Debug, Clone, Copy)]
pub(super) struct Reduction {
    pub(super) source_width: usize,
    pub(super) source_height: usize,
    factor: usize,
}

impl Reduction {
    /// The largest reduction that still leaves at least `long_edge`, and more where the result
    /// would be bigger than a full decode may be.
    pub(super) fn to_fit(width: usize, height: usize, long_edge: Option<u32>) -> Result<Self> {
        let pixels = width as u64 * height as u64;
        if width.max(height) > MAX_SOURCE_EDGE || pixels > MAX_SOURCE_PIXELS {
            return Err(Error::ImageTooLarge { width, height });
        }
        if pixels == 0 {
            return Err(Error::Corrupt("the picture has no size"));
        }
        let wanted_factor = long_edge.map_or(1, |edge| width.max(height) / edge.max(1) as usize);
        let mut factor = wanted_factor.max(1);
        while reject_oversized_image(width.div_ceil(factor), height.div_ceil(factor)).is_err() {
            factor += 1;
        }
        Ok(Self {
            source_width: width,
            source_height: height,
            factor,
        })
    }

    pub(super) fn reduced_width(self) -> usize {
        self.source_width.div_ceil(self.factor)
    }

    pub(super) fn reduced_height(self) -> usize {
        self.source_height.div_ceil(self.factor)
    }
}

/// Takes the rows of a picture from top to bottom and keeps only the reduced picture.
pub(super) struct Reducer {
    reduction: Reduction,
    channels: usize,
    column_sums: Vec<u64>,
    summed_rows: usize,
    pushed_rows: usize,
    reduced: Vec<u8>,
}

impl Reducer {
    pub(super) fn new(reduction: Reduction, channels: usize) -> Self {
        let row_length = reduction.reduced_width() * channels;
        Self {
            reduction,
            channels,
            column_sums: vec![0; row_length],
            summed_rows: 0,
            pushed_rows: 0,
            reduced: Vec::with_capacity(row_length * reduction.reduced_height()),
        }
    }

    pub(super) fn push_row(&mut self, row: &[u8]) {
        debug_assert_eq!(row.len(), self.reduction.source_width * self.channels);
        debug_assert!(self.pushed_rows < self.reduction.source_height);
        self.pushed_rows += 1;
        if self.reduction.factor == 1 {
            self.reduced.extend_from_slice(row);
            return;
        }
        let blocks = row.chunks(self.reduction.factor * self.channels);
        for (sums, block) in self.column_sums.chunks_exact_mut(self.channels).zip(blocks) {
            for pixel in block.chunks_exact(self.channels) {
                for (sum, &sample) in sums.iter_mut().zip(pixel) {
                    *sum += u64::from(sample);
                }
            }
        }
        self.summed_rows += 1;
        if self.summed_rows == self.reduction.factor {
            self.emit_averaged_row();
        }
    }

    pub(super) fn finish(mut self) -> Result<Vec<u8>> {
        if self.pushed_rows < self.reduction.source_height {
            return Err(Error::Corrupt("the picture ends early"));
        }
        if self.summed_rows > 0 {
            self.emit_averaged_row();
        }
        Ok(self.reduced)
    }

    fn emit_averaged_row(&mut self) {
        let factor = self.reduction.factor;
        let columns = self.column_sums.chunks_exact_mut(self.channels);
        for (column, sums) in columns.enumerate() {
            let block_width = factor.min(self.reduction.source_width - column * factor);
            let count = (block_width * self.summed_rows) as u64;
            for sum in sums {
                self.reduced.push(((*sum + count / 2) / count) as u8);
                *sum = 0;
            }
        }
        self.summed_rows = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_each_square_and_what_is_left_of_one_at_the_edges() {
        let reduction = Reduction::to_fit(5, 3, Some(2)).unwrap();
        let mut reducer = Reducer::new(reduction, 1);

        for row in [[0, 20, 40, 60, 80], [20, 40, 60, 80, 100], [1, 2, 3, 4, 5]] {
            reducer.push_row(&row);
        }

        assert_eq!(
            (reduction.reduced_width(), reduction.reduced_height()),
            (3, 2)
        );
        assert_eq!(reducer.finish().unwrap(), [20, 60, 90, 2, 4, 5]);
    }
}
