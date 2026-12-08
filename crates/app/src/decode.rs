use fast_image_resize as resize;
use photorig_preview::RgbaImage;

use crate::error::AppError;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scaled_copy_keeps_the_aspect_ratio() {
        let large = RgbaImage {
            width: 640,
            height: 424,
            pixels: vec![128; 640 * 424 * 4],
        };

        let shrunk = scaled_copy(&large, 320).unwrap();

        assert_eq!((shrunk.width, shrunk.height), (320, 212));
    }
}
