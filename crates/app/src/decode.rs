use cull_core::Orientation;
use fast_image_resize as resize;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::error::AppError;

const BYTES_PER_PIXEL: usize = 4;

pub(crate) struct RgbaImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

pub(crate) fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, AppError> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(20_000)
        .set_max_height(20_000);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let pixels = decoder.decode().map_err(|error| AppError::DecodeJpeg {
        reason: error.to_string(),
    })?;
    let Some((width, height)) = decoder.dimensions() else {
        return Err(AppError::DecodeJpeg {
            reason: "no dimensions".into(),
        });
    };
    Ok(RgbaImage {
        width: width as u32,
        height: height as u32,
        pixels,
    })
}

pub(crate) fn shrink_to_edge(image: RgbaImage, longest_edge: u32) -> Result<RgbaImage, AppError> {
    if image.width.max(image.height) <= longest_edge {
        return Ok(image);
    }
    scaled_copy(&image, longest_edge)
}

pub(crate) fn scaled_copy(image: &RgbaImage, longest_edge: u32) -> Result<RgbaImage, AppError> {
    let (width, height) = fitted_size(image.width, image.height, longest_edge);
    let resize_failed = |reason: String| AppError::Resize { reason };
    let source = resize::images::ImageRef::new(
        image.width,
        image.height,
        &image.pixels,
        resize::PixelType::U8x4,
    )
    .map_err(|error| resize_failed(error.to_string()))?;
    let mut target = resize::images::Image::new(width, height, resize::PixelType::U8x4);
    let options = resize::ResizeOptions::new()
        .resize_alg(resize::ResizeAlg::Convolution(
            resize::FilterType::CatmullRom,
        ))
        .use_alpha(false);
    resize::Resizer::new()
        .resize(&source, &mut target, &options)
        .map_err(|error| resize_failed(error.to_string()))?;
    Ok(RgbaImage {
        width,
        height,
        pixels: target.into_vec(),
    })
}

fn fitted_size(width: u32, height: u32, longest_edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    let edge = longest_edge.min(longest);
    let scaled = |side: u32| ((side * edge + longest / 2) / longest).max(1);
    (scaled(width), scaled(height))
}

pub(crate) fn turn_upright(image: RgbaImage, orientation: Orientation) -> RgbaImage {
    if orientation == Orientation::Normal {
        return image;
    }
    let (width, height) = (image.width as usize, image.height as usize);
    let (upright_width, upright_height) = if orientation.swaps_dimensions() {
        (height, width)
    } else {
        (width, height)
    };
    let (source_pixels, _) = image.pixels.as_chunks::<BYTES_PER_PIXEL>();
    let pixels = (0..upright_height)
        .flat_map(|y| (0..upright_width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let (source_x, source_y) = source_position(orientation, x, y, width, height);
            source_pixels[source_y * width + source_x]
        })
        .collect();
    RgbaImage {
        width: upright_width as u32,
        height: upright_height as u32,
        pixels,
    }
}

fn source_position(
    orientation: Orientation,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> (usize, usize) {
    match orientation {
        Orientation::Normal => (x, y),
        Orientation::FlipH => (width - 1 - x, y),
        Orientation::Rotate180 => (width - 1 - x, height - 1 - y),
        Orientation::FlipV => (x, height - 1 - y),
        Orientation::Transpose => (y, x),
        Orientation::Rotate90 => (y, height - 1 - x),
        Orientation::Transverse => (width - 1 - y, height - 1 - x),
        Orientation::Rotate270 => (width - 1 - y, x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED_THEN_GREEN: [u8; 8] = [255, 0, 0, 255, 0, 255, 0, 255];

    fn red_then_green() -> RgbaImage {
        RgbaImage {
            width: 2,
            height: 1,
            pixels: RED_THEN_GREEN.to_vec(),
        }
    }

    #[test]
    fn a_quarter_turn_clockwise_stacks_a_row_top_to_bottom() {
        let turned = turn_upright(red_then_green(), Orientation::Rotate90);

        assert_eq!((turned.width, turned.height), (1, 2));
        assert_eq!(turned.pixels, RED_THEN_GREEN);
    }

    #[test]
    fn a_quarter_turn_counter_clockwise_stacks_a_row_bottom_to_top() {
        let turned = turn_upright(red_then_green(), Orientation::Rotate270);

        assert_eq!(turned.pixels, [0, 255, 0, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn shrinking_keeps_the_aspect_ratio_and_never_enlarges() {
        let large = RgbaImage {
            width: 640,
            height: 424,
            pixels: vec![128; 640 * 424 * 4],
        };

        let shrunk = shrink_to_edge(large, 320).unwrap();
        let untouched = shrink_to_edge(red_then_green(), 320).unwrap();

        assert_eq!((shrunk.width, shrunk.height), (320, 212));
        assert_eq!((untouched.width, untouched.height), (2, 1));
    }
}
