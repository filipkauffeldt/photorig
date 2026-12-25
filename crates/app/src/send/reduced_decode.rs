use std::path::Path;

use photorig_core::is_picture_path;
use photorig_meta::Crop;
use photorig_preview::{RawFile, RgbaImage, decode_jpeg, jpeg_frame_size};

use super::error::SendError;
use super::source_facts::{SourceFacts, largest_embedded_preview, read_source_facts};
use crate::crop_geometry::cropped_long_edge;
use crate::crop_picture::have_the_same_shape;
use crate::facts::is_jpeg;
use crate::picture_file;

// Rounding in the decoder's resize and in the cut may each lose a pixel.
const ROUNDING_MARGIN: f32 = 2.0;

pub(super) fn decode_no_larger_than_needed(
    source: &Path,
    long_edge: u32,
    crop: Option<Crop>,
) -> Result<(RgbaImage, SourceFacts), SendError> {
    let pixels = match (is_jpeg(source), is_picture_path(source)) {
        (true, _) => reduced_jpeg(source, long_edge, crop)?,
        (_, true) => reduced_picture(source, long_edge, crop)?,
        (false, false) => reduced_raw_preview(source, long_edge, crop)?,
    };
    Ok((pixels, read_source_facts(source)?))
}

fn reduced_jpeg(source: &Path, long_edge: u32, crop: Option<Crop>) -> Result<RgbaImage, SendError> {
    let bytes = std::fs::read(source).map_err(|failure| SendError::unreadable(source, failure))?;
    let edge = edge_to_decode(long_edge, crop, jpeg_frame_size(&bytes));
    decode_jpeg(&bytes, Some(edge)).map_err(|failure| SendError::undecodable(source, failure))
}

// Only TIFF, PNG and PSD files come here, and Export never crops those.
fn reduced_picture(
    source: &Path,
    long_edge: u32,
    crop: Option<Crop>,
) -> Result<RgbaImage, SendError> {
    debug_assert!(crop.is_none());
    picture_file::decode_while_wanted(source, Some(long_edge), &|| true)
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
            .and_then(|bytes| preview.decode(&bytes, Some(edge)));
        match decoded {
            Ok(pixels) => return Ok(pixels),
            Err(failure) => last_failure = failure,
        }
    }
    Err(undecodable(last_failure))
}

// The long edge to decode to, so that the crop of it is still no shorter than `long_edge`.
fn edge_to_decode(long_edge: u32, crop: Option<Crop>, stored_size: Option<(u32, u32)>) -> u32 {
    let Some(crop) = crop else {
        return long_edge;
    };
    let Some((width, height)) = stored_size else {
        return u32::MAX;
    };
    match cropped_long_edge(crop, (width, height)) {
        Some(kept) => {
            let needed = long_edge as f32 * width.max(height) as f32 / kept + ROUNDING_MARGIN;
            (needed.ceil() as u32).max(long_edge)
        }
        None => long_edge,
    }
}
