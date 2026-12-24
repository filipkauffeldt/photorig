use photorig_preview::RgbaImage;

use crate::zoom_geometry::Viewport;

const PANNING_MARGIN: f32 = 0.5;
const SCALING_ROUNDS_BY: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Region {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PixelBounds {
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Region {
    pub(crate) fn at([across, down]: [f32; 2]) -> Region {
        Region {
            left: across,
            top: down,
            right: across,
            bottom: down,
        }
    }

    pub(crate) fn width(&self) -> f32 {
        self.right - self.left
    }

    pub(crate) fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub(crate) fn contains(&self, inner: &Region) -> bool {
        self.left <= inner.left
            && self.top <= inner.top
            && self.right >= inner.right
            && self.bottom >= inner.bottom
    }

    pub(crate) fn with_panning_margin(&self) -> Region {
        let across = self.width() * PANNING_MARGIN;
        let down = self.height() * PANNING_MARGIN;
        Region {
            left: (self.left - across).max(0.0),
            top: (self.top - down).max(0.0),
            right: (self.right + across).min(1.0),
            bottom: (self.bottom + down).min(1.0),
        }
    }

    pub(crate) fn upright(&self, clockwise_quarters: u8) -> Region {
        (0..clockwise_quarters % 4).fold(*self, |region, _| region.turned_back_a_quarter())
    }

    pub(crate) fn shown(&self, clockwise_quarters: u8) -> Region {
        (0..clockwise_quarters % 4).fold(*self, |region, _| region.turned_a_quarter())
    }

    fn turned_a_quarter(&self) -> Region {
        Region {
            left: 1.0 - self.bottom,
            top: self.left,
            right: 1.0 - self.top,
            bottom: self.right,
        }
    }

    fn turned_back_a_quarter(&self) -> Region {
        Region {
            left: self.top,
            top: 1.0 - self.right,
            right: self.bottom,
            bottom: 1.0 - self.left,
        }
    }
}

pub(crate) fn shown_region(origin: [f32; 2], picture: [f32; 2], viewport: Viewport) -> Region {
    let fraction_at =
        |axis: usize, edge: f32| ((edge - origin[axis]) / picture[axis]).clamp(0.0, 1.0);
    Region {
        left: fraction_at(0, 0.0),
        top: fraction_at(1, 0.0),
        right: fraction_at(0, viewport.size[0]),
        bottom: fraction_at(1, viewport.size[1]),
    }
}

pub(crate) fn pixel_bounds(region: &Region, (width, height): (u32, u32)) -> PixelBounds {
    // `fraction * length` can round onto a whole pixel that divides back to inside the region.
    let first = |fraction: f32, length: u32| {
        let pixel = ((fraction * length as f32).floor() as u32).min(length.saturating_sub(1));
        match pixel as f32 / length as f32 > fraction {
            true => pixel.saturating_sub(1),
            false => pixel,
        }
    };
    let past_last = |fraction: f32, length: u32| {
        let pixel = ((fraction * length as f32).ceil() as u32).min(length);
        match (pixel as f32 / length as f32) < fraction {
            true => (pixel + 1).min(length),
            false => pixel,
        }
    };
    let left = first(region.left, width);
    let top = first(region.top, height);
    PixelBounds {
        left,
        top,
        width: past_last(region.right, width).max(left + 1) - left,
        height: past_last(region.bottom, height).max(top + 1) - top,
    }
}

impl PixelBounds {
    pub(crate) fn as_region(&self, (width, height): (u32, u32)) -> Region {
        let across = |pixels: u32| pixels as f32 / width.max(1) as f32;
        let down = |pixels: u32| pixels as f32 / height.max(1) as f32;
        Region {
            left: across(self.left),
            top: down(self.top),
            right: across(self.left + self.width),
            bottom: down(self.top + self.height),
        }
    }
}

pub(crate) fn cropped(picture: &RgbaImage, bounds: PixelBounds) -> RgbaImage {
    const BYTES_PER_PIXEL: usize = 4;
    let row_length = bounds.width as usize * BYTES_PER_PIXEL;
    let mut pixels = Vec::with_capacity(row_length * bounds.height as usize);
    for row in bounds.top..bounds.top + bounds.height {
        let start =
            (row as usize * picture.width as usize + bounds.left as usize) * BYTES_PER_PIXEL;
        pixels.extend_from_slice(&picture.pixels[start..start + row_length]);
    }
    RgbaImage {
        width: bounds.width,
        height: bounds.height,
        pixels,
    }
}

pub(crate) fn cropped_to_shape(picture: RgbaImage, shape: Option<(u32, u32)>) -> RgbaImage {
    let Some(shape) = shape else {
        return picture;
    };
    let bounds = centred_bounds_of_shape((picture.width, picture.height), shape);
    match (bounds.width, bounds.height) == (picture.width, picture.height) {
        true => picture,
        false => cropped(&picture, bounds),
    }
}

pub(crate) fn centred_bounds_of_shape(
    (width, height): (u32, u32),
    (shape_width, shape_height): (u32, u32),
) -> PixelBounds {
    let in_proportion = |side: u32, numerator: u32, denominator: u32| {
        let denominator = u64::from(denominator.max(1));
        ((u64::from(side) * u64::from(numerator) + denominator / 2) / denominator) as u32
    };
    let cut_to = |side: u32, fitting: u32| match side > fitting + SCALING_ROUNDS_BY {
        true => fitting,
        false => side,
    };
    let kept_width = cut_to(width, in_proportion(height, shape_width, shape_height));
    let kept_height = cut_to(height, in_proportion(width, shape_height, shape_width));
    PixelBounds {
        left: (width - kept_width) / 2,
        top: (height - kept_height) / 2,
        width: kept_width,
        height: kept_height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT_STRIP: Region = Region {
        left: 0.0,
        top: 0.25,
        right: 0.25,
        bottom: 0.5,
    };

    #[test]
    fn the_shown_region_is_the_part_of_the_picture_inside_the_viewport() {
        let viewport = Viewport::pane([500.0, 400.0]);

        let shown = shown_region([-1000.0, -200.0], [2000.0, 1600.0], viewport);

        assert_eq!(
            shown,
            Region {
                left: 0.5,
                top: 0.125,
                right: 0.75,
                bottom: 0.375,
            }
        );
    }

    #[test]
    fn a_panning_margin_widens_the_region_by_half_on_each_side_within_the_picture() {
        let widened = LEFT_STRIP.with_panning_margin();

        assert_eq!(
            widened,
            Region {
                left: 0.0,
                top: 0.125,
                right: 0.375,
                bottom: 0.625,
            }
        );
        assert!(widened.contains(&LEFT_STRIP) && !LEFT_STRIP.contains(&widened));
    }

    #[test]
    fn a_region_shown_turned_maps_back_onto_the_upright_picture() {
        let shown_a_quarter_clockwise = LEFT_STRIP.shown(1);

        assert_eq!(
            shown_a_quarter_clockwise,
            Region {
                left: 0.5,
                top: 0.0,
                right: 0.75,
                bottom: 0.25,
            }
        );
        for quarters in 0..4 {
            assert_eq!(LEFT_STRIP.shown(quarters).upright(quarters), LEFT_STRIP);
        }
    }

    #[test]
    fn pixel_bounds_cover_the_region_and_never_leave_the_picture() {
        let bounds = pixel_bounds(
            &Region {
                left: 0.1,
                top: 0.95,
                right: 0.335,
                bottom: 1.0,
            },
            (100, 10),
        );

        assert_eq!(
            bounds,
            PixelBounds {
                left: 10,
                top: 9,
                width: 24,
                height: 1,
            }
        );
    }

    #[test]
    fn the_pixels_cut_for_a_region_hold_all_of_it() {
        let asked_for_on_a_3872_by_2592_picture = Region {
            left: 0.2771178,
            top: 0.2210648,
            right: 0.7228823,
            bottom: 0.7789352,
        };
        let held = pixel_bounds(&asked_for_on_a_3872_by_2592_picture, (3872, 2592))
            .as_region((3872, 2592));
        assert!(held.contains(&asked_for_on_a_3872_by_2592_picture));

        for size in [2592, 3872, 4024, 6048, 8256] {
            for edge in 1..size {
                let exact = edge as f32 / size as f32;
                for fraction in [exact.next_down(), exact, exact.next_up()] {
                    let region = Region::at([fraction, fraction]);
                    let held = pixel_bounds(&region, (size, size)).as_region((size, size));
                    assert!(held.contains(&region), "{fraction} of {size}: {held:?}");
                }
            }
        }
    }

    #[test]
    fn cropping_copies_the_bounded_pixels_row_by_row() {
        let picture = RgbaImage {
            width: 3,
            height: 2,
            pixels: (0..24).collect(),
        };
        let bounds = PixelBounds {
            left: 1,
            top: 0,
            width: 2,
            height: 2,
        };

        let crop = cropped(&picture, bounds);

        assert_eq!((crop.width, crop.height), (2, 2));
        assert_eq!(
            crop.pixels,
            [4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20, 21, 22, 23]
        );
    }
}
