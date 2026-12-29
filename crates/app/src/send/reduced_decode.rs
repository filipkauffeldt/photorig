use std::path::Path;

use photorig_core::is_picture_path;
use photorig_meta::Crop;
use photorig_preview::{RawFile, RgbaImage, decode_jpeg_at_least, jpeg_frame_size};

use super::error::SendError;
use super::source_facts::{SourceFacts, largest_embedded_preview, read_source_facts};
use crate::crop_geometry::cropped_long_edge;
use crate::crop_picture::have_the_same_shape;
use crate::facts::is_jpeg;
use crate::picture_file;

// A resize from barely more pixels than asked for loses fine detail: measured on Nikon, Sony and
// Canon JPEGs, 1.5 times keeps 94% or more of what a full decode gives.
const DECODED_PER_RESIZED_PIXEL: f32 = 1.5;

pub(super) fn decode_with_detail_to_spare(
    source: &Path,
    long_edge: u32,
    crop: Option<Crop>,
) -> Result<(RgbaImage, SourceFacts), SendError> {
    let pixels = match (is_jpeg(source), is_picture_path(source)) {
        (true, _) => reduced_jpeg(source, long_edge, crop)?,
        (_, true) => whole_picture(source)?,
        (false, false) => reduced_raw_preview(source, long_edge, crop)?,
    };
    Ok((pixels, read_source_facts(source)?))
}

fn reduced_jpeg(source: &Path, long_edge: u32, crop: Option<Crop>) -> Result<RgbaImage, SendError> {
    let bytes = std::fs::read(source).map_err(|failure| SendError::unreadable(source, failure))?;
    let edge = edge_to_decode(long_edge, crop, jpeg_frame_size(&bytes));
    decode_jpeg_at_least(&bytes, edge).map_err(|failure| SendError::undecodable(source, failure))
}

fn whole_picture(source: &Path) -> Result<RgbaImage, SendError> {
    picture_file::decode_while_wanted(source, None, &|| true)
        .map(|picture| picture.pixels)
        .map_err(|failure| SendError::undecodable(source, failure))
}

// The preview chosen for the size, then the others, largest first, while one fails.
fn reduced_raw_preview(
    source: &Path,
    long_edge: u32,
    crop: Option<Crop>,
) -> Result<RgbaImage, SendError> {
    let undecodable = |failure| SendError::undecodable(source, failure);
    let mut file = RawFile::open(source).map_err(undecodable)?;
    let whole_frame = largest_embedded_preview(&file.info).map(|whole| (whole.width, whole.height));
    let edge = edge_to_decode(long_edge, crop, whole_frame);
    let preferred = *file.info.require_preview_for(edge).map_err(undecodable)?;
    let others = file.info.previews.iter().rev().copied();
    let mut candidates = vec![preferred];
    candidates.extend(others.filter(|&preview| preview != preferred));
    // A crop is a fraction of the whole frame, which a letterboxed thumbnail does not show.
    if let (Some(_), Some(whole_frame)) = (crop, whole_frame) {
        candidates
            .retain(|preview| have_the_same_shape((preview.width, preview.height), whole_frame));
    }
    let mut last_failure = file.info.missing_preview();
    for preview in candidates {
        let decoded = file
            .read(&preview)
            .and_then(|bytes| preview.decode_at_least(&bytes, edge));
        match decoded {
            Ok(pixels) => return Ok(pixels),
            Err(failure) => last_failure = failure,
        }
    }
    Err(undecodable(last_failure))
}

fn edge_to_decode(long_edge: u32, crop: Option<Crop>, stored_size: Option<(u32, u32)>) -> u32 {
    let kept_edge = long_edge as f32 * DECODED_PER_RESIZED_PIXEL;
    let whole_edge = match (crop, stored_size) {
        (None, _) => kept_edge,
        (Some(_), None) => return u32::MAX,
        (Some(crop), Some((width, height))) => match cropped_long_edge(crop, (width, height)) {
            Some(kept) => kept_edge * (width.max(height) as f32 / kept).max(1.0),
            None => kept_edge,
        },
    };
    whole_edge.ceil() as u32
}

#[cfg(test)]
mod tests {
    use photorig_core::Orientation;
    use photorig_meta::PhotoMetadata;
    use photorig_preview::{decode_jpeg, encode_jpeg};

    use super::*;
    use crate::send::embedded_camera_tests::{camera_facts, raw_with_previews};
    use crate::send::render::{RenderSpec, render_jpeg, render_jpeg_from_a_reduced_decode};

    const DARK: u8 = 40;
    const BRIGHT: u8 = 210;

    fn picture_of(width: u32, height: u32, brightness_at: impl Fn(u32) -> u8) -> RgbaImage {
        let row: Vec<u8> = (0..width)
            .flat_map(|column| [[brightness_at(column); 3].as_slice(), &[255]].concat())
            .collect();
        RgbaImage {
            width,
            height,
            pixels: row.repeat(height as usize),
        }
    }

    fn resized_to(long_edge: u32, crop: Option<Crop>) -> RenderSpec {
        RenderSpec {
            quality: 95,
            size_limit_bytes: None,
            crop,
            long_edge: Some(long_edge),
            convert_to_srgb: false,
            watermark: None,
            orientation: Orientation::Normal,
        }
    }

    fn contrast(image: &RgbaImage) -> f32 {
        let (pixels, _) = image.pixels.as_chunks::<4>();
        let steps = pixels
            .windows(2)
            .map(|pair| f32::from(pair[0][0].abs_diff(pair[1][0])));
        steps.sum::<f32>() / pixels.len() as f32
    }

    #[test]
    fn a_size_barely_under_the_small_preview_is_made_from_the_full_one() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.nef");
        let small = encode_jpeg(&picture_of(162, 108, |_| DARK), 95).unwrap();
        let full = encode_jpeg(&picture_of(600, 400, |_| BRIGHT), 95).unwrap();
        std::fs::write(
            &source,
            raw_with_previews(&camera_facts(None), &[&small, &full]),
        )
        .unwrap();

        let (decoded, _) = decode_with_detail_to_spare(&source, 160, None).unwrap();

        assert!(decoded.pixels[0].abs_diff(BRIGHT) < 5);
        assert!(decoded.width >= 240);
    }

    #[test]
    fn a_cropped_and_resized_export_is_as_sharp_as_one_from_a_full_decode() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.jpg");
        let stripes = picture_of(1600, 240, |column| match (column / 5) % 2 {
            0 => DARK,
            _ => BRIGHT,
        });
        std::fs::write(&source, encode_jpeg(&stripes, 95).unwrap()).unwrap();
        let middle_half = Crop {
            left: 0.25,
            top: 0.25,
            right: 0.75,
            bottom: 0.75,
            angle_degrees: 0.0,
        };
        let spec = resized_to(400, Some(middle_half));
        let metadata = PhotoMetadata::default();

        let from_full = render_jpeg(&source, &spec, &metadata).unwrap();
        let from_reduced = render_jpeg_from_a_reduced_decode(&source, &spec, &metadata).unwrap();

        let from_full = decode_jpeg(&from_full, None).unwrap();
        let from_reduced = decode_jpeg(&from_reduced, None).unwrap();
        assert_eq!((from_reduced.width, from_reduced.height), (400, 60));
        assert!(contrast(&from_reduced) > contrast(&from_full) * 0.9);
    }
}
