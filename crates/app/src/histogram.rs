use photorig_preview::RgbaImage;

pub(crate) const BIN_COUNT: usize = 256;
const CLIPPED_BINS: usize = 2;
const CLIPPING_SHARE: f64 = 0.005;
const RED_WEIGHT: u32 = 54;
const GREEN_WEIGHT: u32 = 183;
const BLUE_WEIGHT: u32 = 19;
const WEIGHT_SHIFT: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PictureKind {
    GridThumbnail,
    File,
    LoupeScreen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Histogram {
    bins: [u32; BIN_COUNT],
    pixel_count: u64,
}

impl Histogram {
    pub(crate) fn of_luminance(image: &RgbaImage) -> Self {
        Self::of_rgba_luminance(&image.pixels)
    }

    pub(crate) fn of_rgba_luminance(rgba: &[u8]) -> Self {
        let mut bins = [0; BIN_COUNT];
        for pixel in rgba.as_chunks::<4>().0 {
            let [red, green, blue, _] = pixel.map(u32::from);
            let luminance =
                (RED_WEIGHT * red + GREEN_WEIGHT * green + BLUE_WEIGHT * blue) >> WEIGHT_SHIFT;
            bins[luminance as usize] += 1;
        }
        Self::of_bins(bins)
    }

    pub(crate) fn of_bins(bins: [u32; BIN_COUNT]) -> Self {
        let pixel_count = bins.iter().map(|&count| u64::from(count)).sum();
        Self { bins, pixel_count }
    }

    pub(crate) fn pixel_count(&self) -> u64 {
        self.pixel_count
    }

    pub(crate) fn clips_shadows(&self) -> bool {
        self.share_in(&self.bins[..CLIPPED_BINS]) >= CLIPPING_SHARE
    }

    pub(crate) fn clips_highlights(&self) -> bool {
        self.share_in(&self.bins[BIN_COUNT - CLIPPED_BINS..]) >= CLIPPING_SHARE
    }

    pub(crate) fn heights(&self) -> [f32; BIN_COUNT] {
        let tallest_inside = self.smoothed(&self.bins_without_the_clipped_ends())[1..BIN_COUNT - 1]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max);
        self.smoothed(&self.bins.map(|count| count as f32))
            .map(|count| match tallest_inside > 0.0 {
                true => (count / tallest_inside).min(1.0),
                false => 0.0,
            })
    }

    fn bins_without_the_clipped_ends(&self) -> [f32; BIN_COUNT] {
        let mut inside = self.bins.map(|count| count as f32);
        inside[0] = 0.0;
        inside[BIN_COUNT - 1] = 0.0;
        inside
    }

    fn smoothed(&self, counts: &[f32; BIN_COUNT]) -> [f32; BIN_COUNT] {
        let count_at = |bin: isize| match usize::try_from(bin) {
            Ok(bin) if bin < BIN_COUNT => counts[bin],
            _ => 0.0,
        };
        std::array::from_fn(|bin| {
            let bin = bin as isize;
            (count_at(bin - 1) + 2.0 * count_at(bin) + count_at(bin + 1)) / 4.0
        })
    }

    fn share_in(&self, bins: &[u32]) -> f64 {
        match self.pixel_count {
            0 => 0.0,
            total => bins.iter().map(|&count| u64::from(count)).sum::<u64>() as f64 / total as f64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture_of(pixels: &[[u8; 3]]) -> RgbaImage {
        RgbaImage {
            width: pixels.len() as u32,
            height: 1,
            pixels: pixels
                .iter()
                .flat_map(|&[red, green, blue]| [red, green, blue, 255])
                .collect(),
        }
    }

    fn flat(value: u8, count: usize) -> Vec<[u8; 3]> {
        vec![[value; 3]; count]
    }

    #[test]
    fn a_mid_grey_picture_fills_the_middle_bin_and_clips_nothing() {
        let histogram = Histogram::of_luminance(&picture_of(&flat(128, 1000)));

        assert!(!histogram.clips_shadows());
        assert!(!histogram.clips_highlights());
        let heights = histogram.heights();
        assert_eq!(heights[128], 1.0);
        assert_eq!(heights[10], 0.0);
    }

    #[test]
    fn a_blown_sky_lights_the_highlight_mark_only() {
        let mut pixels = flat(255, 100);
        pixels.extend(flat(100, 900));

        let histogram = Histogram::of_luminance(&picture_of(&pixels));

        assert!(histogram.clips_highlights());
        assert!(!histogram.clips_shadows());
    }

    #[test]
    fn crushed_blacks_light_the_shadow_mark_only() {
        let mut pixels = flat(0, 100);
        pixels.extend(flat(100, 900));

        let histogram = Histogram::of_luminance(&picture_of(&pixels));

        assert!(histogram.clips_shadows());
        assert!(!histogram.clips_highlights());
    }

    #[test]
    fn a_stray_clipped_pixel_does_not_count_as_clipping() {
        let mut pixels = flat(255, 1);
        pixels.extend(flat(100, 9999));

        assert!(!Histogram::of_luminance(&picture_of(&pixels)).clips_highlights());
    }

    #[test]
    fn luminance_weighs_green_above_red_above_blue() {
        let luminance_bin = |pixel: [u8; 3]| {
            let histogram = Histogram::of_luminance(&picture_of(&[pixel]));
            histogram.bins.iter().position(|&count| count == 1).unwrap()
        };

        assert!(luminance_bin([0, 255, 0]) > luminance_bin([255, 0, 0]));
        assert!(luminance_bin([255, 0, 0]) > luminance_bin([0, 0, 255]));
        assert_eq!(luminance_bin([255, 255, 255]), 255);
        assert_eq!(luminance_bin([0, 0, 0]), 0);
    }

    #[test]
    fn the_clipped_end_bins_do_not_flatten_the_rest_of_the_curve() {
        let mut pixels = flat(255, 5000);
        pixels.extend(flat(90, 100));

        let heights = Histogram::of_luminance(&picture_of(&pixels)).heights();

        assert_eq!(heights[90], 1.0);
        assert_eq!(heights[255], 1.0);
    }

    #[test]
    fn an_empty_picture_has_an_empty_flat_curve_and_no_clipping() {
        let histogram = Histogram::of_luminance(&picture_of(&[]));

        assert!(!histogram.clips_highlights() && !histogram.clips_shadows());
        assert!(histogram.heights().iter().all(|&height| height == 0.0));
    }
}
