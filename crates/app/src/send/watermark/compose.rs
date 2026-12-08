use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use photorig_preview::RgbaImage;

use super::{GridPosition, LARGEST_PERCENT, SMALLEST_PERCENT, WatermarkError};

const MARGIN_PERCENT_OF_LONG_EDGE: u32 = 2;
const OPAQUE: u32 = 255;

pub(super) fn scale_for_photo(
    mark: RgbaImage,
    photo: &RgbaImage,
    size_percent: u8,
) -> Result<RgbaImage, WatermarkError> {
    let (width, height) = size_for_photo(&mark, photo, size_percent);
    if (width, height) == (mark.width, mark.height) {
        return Ok(mark);
    }
    resize_keeping_transparent_edges_clean(&mark, width, height)
}

fn size_for_photo(mark: &RgbaImage, photo: &RgbaImage, size_percent: u8) -> (u32, u32) {
    let percent = u32::from(size_percent.clamp(SMALLEST_PERCENT, LARGEST_PERCENT));
    let wanted_long_edge = (photo.width.max(photo.height) * percent / 100).max(1);
    let mark_long_edge = mark.width.max(mark.height).max(1);
    let fits_the_photo = (
        f64::from(photo.width) / f64::from(mark.width.max(1)),
        f64::from(photo.height) / f64::from(mark.height.max(1)),
    );
    let scale = (f64::from(wanted_long_edge) / f64::from(mark_long_edge))
        .min(fits_the_photo.0)
        .min(fits_the_photo.1);
    let scaled = |edge: u32| ((f64::from(edge) * scale).round() as u32).max(1);
    (scaled(mark.width), scaled(mark.height))
}

fn resize_keeping_transparent_edges_clean(
    mark: &RgbaImage,
    width: u32,
    height: u32,
) -> Result<RgbaImage, WatermarkError> {
    let cannot_scale =
        |failure: &dyn std::fmt::Display| WatermarkError::CannotScale(failure.to_string());
    let source = ImageRef::new(mark.width, mark.height, &mark.pixels, PixelType::U8x4)
        .map_err(|failure| cannot_scale(&failure))?;
    let mut destination = Image::new(width, height, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
        .use_alpha(true);
    Resizer::new()
        .resize(&source, &mut destination, &options)
        .map_err(|failure| cannot_scale(&failure))?;
    Ok(RgbaImage {
        width,
        height,
        pixels: destination.into_vec(),
    })
}

pub(super) fn top_left_on_grid(
    position: GridPosition,
    photo: &RgbaImage,
    mark: &RgbaImage,
) -> (u32, u32) {
    let margin = photo.width.max(photo.height) * MARGIN_PERCENT_OF_LONG_EDGE / 100;
    (
        along_axis(position.column(), photo.width, mark.width, margin),
        along_axis(position.row(), photo.height, mark.height, margin),
    )
}

fn along_axis(cell: u32, photo_length: u32, mark_length: u32, margin: u32) -> u32 {
    let free = photo_length.saturating_sub(mark_length);
    match cell {
        0 => margin.min(free),
        1 => free / 2,
        _ => free.saturating_sub(margin),
    }
}

pub(super) fn blend_onto(
    mut photo: RgbaImage,
    mark: &RgbaImage,
    (left, top): (u32, u32),
    opacity_percent: u8,
) -> RgbaImage {
    let opacity = u32::from(opacity_percent.min(100));
    let visible_width = mark.width.min(photo.width.saturating_sub(left)) as usize;
    let visible_height = mark.height.min(photo.height.saturating_sub(top));
    for mark_row in 0..visible_height {
        let source_start = (mark_row * mark.width) as usize * 4;
        let source_row = &mark.pixels[source_start..source_start + visible_width * 4];
        let destination_start = ((top + mark_row) * photo.width + left) as usize * 4;
        let destination_row =
            &mut photo.pixels[destination_start..destination_start + visible_width * 4];
        blend_row(destination_row, source_row, opacity);
    }
    photo
}

fn blend_row(destination: &mut [u8], source: &[u8], opacity: u32) {
    let (destination_pixels, _) = destination.as_chunks_mut::<4>();
    let (source_pixels, _) = source.as_chunks::<4>();
    for (under, over) in destination_pixels.iter_mut().zip(source_pixels) {
        let weight = (u32::from(over[3]) * opacity + 50) / 100;
        if weight == 0 {
            continue;
        }
        for channel in 0..3 {
            let mixed =
                u32::from(over[channel]) * weight + u32::from(under[channel]) * (OPAQUE - weight);
            under[channel] = ((mixed + OPAQUE / 2) / OPAQUE) as u8;
        }
    }
}
