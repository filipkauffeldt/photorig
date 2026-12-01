//! Turn decoded pixels upright according to EXIF orientation.

use cull_core::Orientation;

use crate::RgbaImage;

/// Side of the square blocks processed at a time, to stay inside the CPU cache when rows
/// become columns.
const BLOCK: usize = 32;

pub fn orient(img: RgbaImage, orientation: Orientation) -> RgbaImage {
    use Orientation as O;
    if orientation == O::Normal {
        return img;
    }
    let (w, h) = (img.width as usize, img.height as usize);
    let (out_w, out_h) = if orientation.swaps_dimensions() {
        (h, w)
    } else {
        (w, h)
    };
    // Where the output pixel (x, y) comes from.
    let source = |x: usize, y: usize| -> (usize, usize) {
        match orientation {
            O::Normal => (x, y),
            O::FlipH => (w - 1 - x, y),
            O::Rotate180 => (w - 1 - x, h - 1 - y),
            O::FlipV => (x, h - 1 - y),
            O::Transpose => (y, x),
            O::Rotate90 => (y, h - 1 - x),
            O::Transverse => (w - 1 - y, h - 1 - x),
            O::Rotate270 => (w - 1 - y, x),
        }
    };

    let (src, _) = img.pixels.as_chunks::<4>();
    let mut pixels = vec![0; img.pixels.len()];
    let (dst, _) = pixels.as_chunks_mut::<4>();
    for by in (0..out_h).step_by(BLOCK) {
        for bx in (0..out_w).step_by(BLOCK) {
            for y in by..(by + BLOCK).min(out_h) {
                for x in bx..(bx + BLOCK).min(out_w) {
                    let (sx, sy) = source(x, y);
                    dst[y * out_w + x] = src[sy * w + sx];
                }
            }
        }
    }
    RgbaImage {
        width: out_w as u32,
        height: out_h as u32,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3x2 image whose pixels are numbered row by row:  0 1 2 / 3 4 5
    fn numbered() -> RgbaImage {
        RgbaImage {
            width: 3,
            height: 2,
            pixels: (0..6u8).flat_map(|i| [i, 0, 0, 255]).collect(),
        }
    }

    #[test]
    fn every_exif_orientation() {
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
        for (exif, width, expected) in cases {
            let out = orient(numbered(), Orientation::from_exif(exif));
            let got: Vec<u8> = out.pixels.chunks(4).map(|p| p[0]).collect();
            assert_eq!((out.width, got), (width, expected.to_vec()), "{exif}");
        }
    }

    #[test]
    fn images_larger_than_a_block_are_fully_covered() {
        let (w, h) = (70, 45);
        let img = RgbaImage {
            width: w,
            height: h,
            pixels: (0..w * h).flat_map(|i| i.to_le_bytes()).collect(),
        };
        let there = orient(img.clone(), Orientation::Rotate90);
        assert_eq!((there.width, there.height), (h, w));
        assert_eq!(orient(there, Orientation::Rotate270), img);
    }
}
