use photorig_core::Orientation;

use crate::RgbaImage;

const CACHE_FRIENDLY_BLOCK_SIDE: usize = 32;

pub fn orient(stored_image: RgbaImage, orientation: Orientation) -> RgbaImage {
    match orientation {
        Orientation::Normal => stored_image,
        _ => remap_to_upright(&stored_image, orientation),
    }
}

fn remap_to_upright(stored_image: &RgbaImage, orientation: Orientation) -> RgbaImage {
    let stored_width = stored_image.width as usize;
    let stored_height = stored_image.height as usize;
    let (upright_width, upright_height) = if orientation.swaps_dimensions() {
        (stored_height, stored_width)
    } else {
        (stored_width, stored_height)
    };

    let (stored_pixels, _) = stored_image.pixels.as_chunks::<4>();
    let mut upright_bytes = vec![0; stored_image.pixels.len()];
    let (upright_pixels, _) = upright_bytes.as_chunks_mut::<4>();
    for block_top in (0..upright_height).step_by(CACHE_FRIENDLY_BLOCK_SIDE) {
        for block_left in (0..upright_width).step_by(CACHE_FRIENDLY_BLOCK_SIDE) {
            let rows = block_top..(block_top + CACHE_FRIENDLY_BLOCK_SIDE).min(upright_height);
            let columns = block_left..(block_left + CACHE_FRIENDLY_BLOCK_SIDE).min(upright_width);
            for row in rows {
                for column in columns.clone() {
                    let (stored_column, stored_row) =
                        stored_position(orientation, (column, row), (stored_width, stored_height));
                    upright_pixels[row * upright_width + column] =
                        stored_pixels[stored_row * stored_width + stored_column];
                }
            }
        }
    }
    RgbaImage {
        width: upright_width as u32,
        height: upright_height as u32,
        pixels: upright_bytes,
    }
}

fn stored_position(
    orientation: Orientation,
    (column, row): (usize, usize),
    (stored_width, stored_height): (usize, usize),
) -> (usize, usize) {
    let last_column = stored_width - 1;
    let last_row = stored_height - 1;
    match orientation {
        Orientation::Normal => (column, row),
        Orientation::FlipH => (last_column - column, row),
        Orientation::Rotate180 => (last_column - column, last_row - row),
        Orientation::FlipV => (column, last_row - row),
        Orientation::Transpose => (row, column),
        Orientation::Rotate90 => (row, last_row - column),
        Orientation::Transverse => (last_column - row, last_row - column),
        Orientation::Rotate270 => (last_column - row, column),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three_by_two_numbered_row_by_row() -> RgbaImage {
        RgbaImage {
            width: 3,
            height: 2,
            pixels: (0..6u8).flat_map(|number| [number, 0, 0, 255]).collect(),
        }
    }

    #[test]
    fn turns_pixels_upright_for_every_exif_orientation() {
        let cases: [(u16, u32, [u8; 6]); 8] = [
            (1, 3, [0, 1, 2, 3, 4, 5]),
            (2, 3, [2, 1, 0, 5, 4, 3]),
            (3, 3, [5, 4, 3, 2, 1, 0]),
            (4, 3, [3, 4, 5, 0, 1, 2]),
            (5, 2, [0, 3, 1, 4, 2, 5]),
            (6, 2, [3, 0, 4, 1, 5, 2]),
            (7, 2, [5, 2, 4, 1, 3, 0]),
            (8, 2, [2, 5, 1, 4, 0, 3]),
        ];
        for (exif_value, expected_width, expected_numbers) in cases {
            let upright = orient(
                three_by_two_numbered_row_by_row(),
                Orientation::from_exif(exif_value),
            );
            let numbers: Vec<u8> = upright.pixels.chunks(4).map(|pixel| pixel[0]).collect();
            assert_eq!(
                (upright.width, numbers),
                (expected_width, expected_numbers.to_vec()),
                "{exif_value}"
            );
        }
    }

    #[test]
    fn covers_every_pixel_of_images_larger_than_one_block() {
        let (width, height) = (70, 45);
        let original = RgbaImage {
            width,
            height,
            pixels: (0..width * height).flat_map(u32::to_le_bytes).collect(),
        };
        let rotated = orient(original.clone(), Orientation::Rotate90);
        assert_eq!((rotated.width, rotated.height), (height, width));
        assert_eq!(orient(rotated, Orientation::Rotate270), original);
    }
}
