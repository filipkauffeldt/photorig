//! Whether a crop can be drawn on the preview a DNG shows: Adobe software cuts the crop into the
//! previews it renders, and nothing in the file says outright that it did.

use std::io::{Read, Seek};

use photorig_preview::RawInfo;

use crate::crop::Crop;
use crate::photomechanic::PHOTORIG_NAMESPACE;
use crate::tiff::TiffBlocks;
use crate::xml::XmlElement;
use crate::xmp::{PropertySpec, described_text, set_described_text, simple};

// States which rendering of an Adobe preview shows the whole photo.
const WHOLE_PREVIEW_PROPERTY: PropertySpec = simple(PHOTORIG_NAMESPACE, "photorig", "WholePreview");
// A preview's sides are rounded to whole pixels.
const ROUNDING_PIXELS: f64 = 1.5;
// Between a camera's frame and preview the shapes differ by under 0.5 %.
const SAME_SHAPE_WITHIN: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DngCropRefusal {
    #[error("the DNG has no preview of the whole photo")]
    NoWholePreview,
    #[error("the DNG's preview is already cropped")]
    PreviewAlreadyCropped,
    #[error("the DNG's preview may already be cropped")]
    PreviewMayBeCropped,
    #[error("the crop is already part of the DNG's picture")]
    CropAlreadyApplied,
}

struct PreviewFacts<'a> {
    frame: (u32, u32),
    preview: (u32, u32),
    is_adobes: bool,
    rendering: Option<&'a str>,
    stated_as_whole: Option<&'a str>,
}

/// `stated` is the crop the DNG shows, its sidecar standing over it.
pub(crate) fn check_that_the_preview_takes_a_crop(
    dng: &mut (impl Read + Seek),
    blocks: &TiffBlocks,
    stated: Option<Crop>,
) -> Result<(), DngCropRefusal> {
    let raw = RawInfo::from_reader(dng).map_err(|_| DngCropRefusal::NoWholePreview)?;
    let shown = raw.preview_for(u32::MAX);
    let Some((frame, preview)) = raw.pixel_size.zip(shown) else {
        return Err(DngCropRefusal::NoWholePreview);
    };
    let rendering = blocks.preview_rendering();
    let inside = blocks.xmp_document();
    let stated_as_whole = inside
        .as_ref()
        .and_then(|document| described_text(document, WHOLE_PREVIEW_PROPERTY));
    judge(
        PreviewFacts {
            frame,
            preview: (preview.width, preview.height),
            is_adobes: blocks.previews_are_adobes(),
            rendering: rendering.as_deref(),
            stated_as_whole: stated_as_whole.as_deref(),
        },
        stated,
    )
}

pub(crate) fn state_that_the_preview_is_whole(document: &mut XmlElement, blocks: &TiffBlocks) {
    if blocks.previews_are_adobes()
        && let Some(rendering) = blocks.preview_rendering()
    {
        set_described_text(document, WHOLE_PREVIEW_PROPERTY, &rendering);
    }
}

fn judge(facts: PreviewFacts, stated: Option<Crop>) -> Result<(), DngCropRefusal> {
    let frame = (f64::from(facts.frame.0), f64::from(facts.frame.1));
    let preview = (f64::from(facts.preview.0), f64::from(facts.preview.1));
    let is_shaped_as_the_frame = has_the_shape(preview, frame);
    let is_shaped_as_the_crop =
        stated.is_some_and(|crop| has_the_shape(preview, cropped_shape(crop, frame)));
    if is_shaped_as_the_crop && !is_shaped_as_the_frame {
        return Err(DngCropRefusal::PreviewAlreadyCropped);
    }
    if !is_nearly_shaped_as(preview, frame) {
        return Err(DngCropRefusal::NoWholePreview);
    }
    if !facts.is_adobes || is_of_the_size(preview, frame) {
        return Ok(());
    }
    // why: an Adobe rendering that cannot be told from the next one cannot be vouched for
    let Some(rendering) = facts.rendering else {
        return Err(DngCropRefusal::PreviewMayBeCropped);
    };
    let is_vouched_for = facts.stated_as_whole == Some(rendering);
    let predates_the_crop = is_shaped_as_the_frame && !is_shaped_as_the_crop;
    match is_vouched_for || stated.is_none() || predates_the_crop {
        true => Ok(()),
        false => Err(DngCropRefusal::PreviewMayBeCropped),
    }
}

// The crop's two corners are those of a rectangle turned clockwise by its angle.
fn cropped_shape(crop: Crop, frame: (f64, f64)) -> (f64, f64) {
    let across = f64::from(crop.right - crop.left) * frame.0;
    let down = f64::from(crop.bottom - crop.top) * frame.1;
    let (sin, cos) = f64::from(crop.angle_degrees).to_radians().sin_cos();
    (across * cos + down * sin, down * cos - across * sin)
}

fn has_the_shape(preview: (f64, f64), shape: (f64, f64)) -> bool {
    (preview.1 - preview.0 * shape.1 / shape.0).abs() <= ROUNDING_PIXELS
}

fn is_nearly_shaped_as(preview: (f64, f64), frame: (f64, f64)) -> bool {
    ((preview.0 / preview.1) / (frame.0 / frame.1) - 1.0).abs() <= SAME_SHAPE_WITHIN
}

fn is_of_the_size(preview: (f64, f64), frame: (f64, f64)) -> bool {
    (preview.0 - frame.0).abs() <= ROUNDING_PIXELS && (preview.1 - frame.1).abs() <= ROUNDING_PIXELS
}

#[cfg(test)]
#[path = "dng_crop_tests.rs"]
pub(crate) mod tests;
