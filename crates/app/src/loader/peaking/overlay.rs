use photorig_core::Orientation;
use photorig_preview::{LumaImage, RgbaImage, orient, sharp_edges};

use crate::detail_region::{PixelBounds, centred_bounds_of_shape};
use crate::theme::colors;

const BYTES_PER_PIXEL: usize = 4;
// A mark covers two by two of the picture's pixels, so that the lines do not break up into dots
// when the picture is scaled down to fit.
const PICTURE_PIXELS_PER_MARK: u32 = 2;

// Some cameras' previews hold the photo between black bars, so the marks go in the middle.
pub(super) fn overlay_over(
    luma: &LumaImage,
    orientation: Orientation,
    shown: (u32, u32),
) -> RgbaImage {
    let turned = |(width, height): (u32, u32)| match orientation.swaps_dimensions() {
        true => (height, width),
        false => (width, height),
    };
    let photo = centred_bounds_of_shape(shown, turned((luma.width, luma.height)));
    let (width, height) = turned((photo.width, photo.height));
    let grid = (
        width.div_ceil(PICTURE_PIXELS_PER_MARK),
        height.div_ceil(PICTURE_PIXELS_PER_MARK),
    );
    let painted = painted(&sharp_edges(luma, grid), grid, (width, height));
    placed(orient(painted, orientation), shown, photo)
}

fn clear_pixel() -> [u8; BYTES_PER_PIXEL] {
    let [red, green, blue, _] = marked_pixel();
    [red, green, blue, 0]
}

fn marked_pixel() -> [u8; BYTES_PER_PIXEL] {
    let color = colors().peaking;
    [color.r, color.g, color.b, color.a].map(|channel| (channel * 255.0).round() as u8)
}

fn painted(marks: &[bool], (across, down): (u32, u32), (width, height): (u32, u32)) -> RgbaImage {
    let marked = marked_pixel();
    let mut pixels = clear_pixel().repeat(width as usize * height as usize);
    let rows = pixels.chunks_exact_mut(width as usize * BYTES_PER_PIXEL);
    for (row, painted_row) in (0..height).zip(rows) {
        let first = (row * down / height * across) as usize;
        let row_of_marks = &marks[first..first + across as usize];
        let painted_pixels = painted_row.as_chunks_mut::<BYTES_PER_PIXEL>().0;
        for (column, pixel) in (0..width).zip(painted_pixels) {
            if row_of_marks[(column * across / width) as usize] {
                *pixel = marked;
            }
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

fn placed(marks: RgbaImage, (width, height): (u32, u32), at: PixelBounds) -> RgbaImage {
    if (marks.width, marks.height) == (width, height) {
        return marks;
    }
    let mut pixels = clear_pixel().repeat(width as usize * height as usize);
    let row_length = marks.width as usize * BYTES_PER_PIXEL;
    for (row, marked_row) in marks.pixels.chunks_exact(row_length).enumerate() {
        let start = ((at.top as usize + row) * width as usize + at.left as usize) * BYTES_PER_PIXEL;
        pixels[start..start + row_length].copy_from_slice(marked_row);
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_land_on_the_turned_photo_between_the_black_bars_of_a_preview() {
        let dark_left_light_right = LumaImage {
            width: 300,
            height: 200,
            pixels: (0..300 * 200)
                .map(|index| if index % 300 < 150 { 60 } else { 200 })
                .collect(),
        };

        let overlay = overlay_over(&dark_left_light_right, Orientation::Rotate90, (400, 300));

        let marked: Vec<(usize, usize)> = (overlay.pixels.as_chunks::<BYTES_PER_PIXEL>().0.iter())
            .enumerate()
            .filter(|(_, pixel)| pixel[3] > 0)
            .map(|(index, _)| (index % 400, index / 400))
            .collect();
        assert_eq!((overlay.width, overlay.height), (400, 300));
        assert!(marked.iter().all(|&(_, row)| (148..=151).contains(&row)));
        let columns = marked.iter().map(|&(column, _)| column);
        assert_eq!(
            (columns.clone().min(), columns.max()),
            (Some(100 + 4), Some(299 - 4))
        );
    }
}
