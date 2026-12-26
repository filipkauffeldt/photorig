use std::borrow::Cow;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use chrono::NaiveDateTime;
use photorig_core::is_picture_path;
use photorig_meta::{
    ExifByteOrder, ExifColorSpace, ExifFacts, encode_exif_tiff, read_jpeg_segments,
    srgb_compatible_profile, stated_or_camera_time, xmp_capture_time,
};
use photorig_preview::{CameraColorSpace, Preview, PreviewFormat, RawFile, RawInfo};

use super::error::SendError;
use crate::build_info::VERSION;
use crate::display_color::{
    UnusableProfile, convert_pixels_to_srgb, icc_profile_is_grey, icc_profile_is_srgb,
    source_profile,
};
use crate::facts::is_jpeg;
use crate::picture_file;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SourceFacts {
    pub(crate) info: RawInfo,
    pub(crate) capture_time: Option<NaiveDateTime>,
    pub(crate) icc_profile: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UnknownColors {
    #[error(transparent)]
    Profile(#[from] UnusableProfile),
    #[error("it is marked uncalibrated and has no color profile")]
    Uncalibrated,
}

pub(crate) fn read_source_facts(source: &Path) -> Result<SourceFacts, SendError> {
    match (is_jpeg(source), is_picture_path(source)) {
        (true, _) => read_jpeg_source_facts(source),
        (_, true) => read_picture_source_facts(source),
        (false, false) => read_raw_source_facts(source),
    }
}

fn read_picture_source_facts(source: &Path) -> Result<SourceFacts, SendError> {
    let header = picture_file::header_of(source)
        .map_err(|failure| SendError::undecodable(source, failure))?;
    // Without a profile the picture is sRGB, whatever its EXIF colour space says.
    let info = RawInfo {
        color_space: None,
        ..header.exif
    };
    Ok(SourceFacts {
        capture_time: stated_or_camera_time(xmp_capture_time(source), info.capture_time),
        info,
        icc_profile: header.icc_profile,
    })
}

// A grey profile does not describe the RGB pixels of a JPEG.
pub(crate) fn has_grey_profile(facts: &SourceFacts) -> bool {
    (facts.icc_profile.as_deref()).is_some_and(icc_profile_is_grey)
}

fn read_jpeg_source_facts(source: &Path) -> Result<SourceFacts, SendError> {
    let file = File::open(source).map_err(|failure| SendError::unreadable(source, failure))?;
    facts_in_jpeg(source, BufReader::new(file))
}

fn read_raw_source_facts(source: &Path) -> Result<SourceFacts, SendError> {
    let mut file =
        RawFile::open(source).map_err(|failure| SendError::undecodable(source, failure))?;
    let jpeg_preview = largest_embedded_preview(&file.info).filter(is_jpeg_preview);
    let preview_bytes = match jpeg_preview {
        Some(preview) => Some(
            file.read(&preview)
                .map_err(|failure| SendError::unreadable(source, failure))?,
        ),
        None => None,
    };
    facts_of_raw(source, file.info, preview_bytes.as_deref())
}

pub(super) fn is_jpeg_preview(preview: &Preview) -> bool {
    preview.format == PreviewFormat::Jpeg
}

pub(super) fn largest_embedded_preview(info: &RawInfo) -> Option<Preview> {
    info.full_jpeg().or(info.previews.last()).copied()
}

pub(super) fn facts_in_jpeg(source: &Path, jpeg: impl Read) -> Result<SourceFacts, SendError> {
    let header = read_jpeg_segments(jpeg).map_err(|failure| {
        SendError::metadata_unusable(source, format!("damaged JPEG header: {failure}"))
    })?;
    let info = match header.exif_tiff() {
        Some(tiff) => RawInfo::from_bytes(tiff).map_err(|failure| {
            SendError::metadata_unusable(source, format!("damaged EXIF data: {failure}"))
        })?,
        None => RawInfo::default(),
    };
    Ok(SourceFacts {
        capture_time: info.capture_time,
        info,
        icc_profile: header.icc_profile(),
    })
}

pub(super) fn facts_of_raw(
    source: &Path,
    info: RawInfo,
    largest_preview_jpeg: Option<&[u8]>,
) -> Result<SourceFacts, SendError> {
    let icc_profile = match largest_preview_jpeg {
        Some(jpeg) => read_jpeg_segments(jpeg)
            .map_err(|failure| {
                SendError::metadata_unusable(
                    source,
                    format!("embedded JPEG preview has a damaged header: {failure}"),
                )
            })?
            .icc_profile(),
        None => None,
    };
    Ok(SourceFacts {
        capture_time: stated_or_camera_time(xmp_capture_time(source), info.capture_time),
        info,
        icc_profile,
    })
}

pub(crate) fn convert_to_srgb(
    source: &Path,
    facts: SourceFacts,
    rgba: &mut [u8],
) -> Result<SourceFacts, SendError> {
    convert_known_colors(&facts, rgba).map_err(|reason| SendError::Unconvertible {
        path: source.to_owned(),
        reason,
    })?;
    Ok(SourceFacts {
        icc_profile: Some(srgb_compatible_profile()),
        ..facts
    })
}

fn convert_known_colors(facts: &SourceFacts, rgba: &mut [u8]) -> Result<(), UnknownColors> {
    match profile_to_embed(facts) {
        Some(profile) => convert_pixels_to_srgb(&profile, rgba)?,
        None if facts.info.color_space == Some(CameraColorSpace::Uncalibrated) => {
            return Err(UnknownColors::Uncalibrated);
        }
        None => {}
    }
    Ok(())
}

pub(super) fn profile_to_embed(facts: &SourceFacts) -> Option<Cow<'_, [u8]>> {
    source_profile(facts.icc_profile.as_deref(), facts.info.color_space)
}

pub(super) fn exif_tiff_for(facts: &SourceFacts, output_size: (u32, u32)) -> Vec<u8> {
    encode_exif_tiff(
        &exif_facts_for(facts, output_size),
        ExifByteOrder::LittleEndian,
    )
}

fn exif_facts_for(facts: &SourceFacts, output_size: (u32, u32)) -> ExifFacts {
    let info = &facts.info;
    ExifFacts {
        camera_make: info.camera_make.clone(),
        camera: info.camera.clone(),
        software: Some(format!("PhotoRig {VERSION}")),
        capture_time: facts.capture_time,
        capture_offset: info.capture_offset.clone(),
        shooting: info.shooting.clone(),
        pixel_size: output_size,
        color_space: color_space_of(facts),
        gps: info.gps,
    }
}

fn color_space_of(facts: &SourceFacts) -> ExifColorSpace {
    match (&facts.icc_profile, facts.info.color_space) {
        (Some(profile), _) if icc_profile_is_srgb(profile) => ExifColorSpace::Srgb,
        (Some(_), _) => ExifColorSpace::Uncalibrated,
        (None, Some(CameraColorSpace::AdobeRgb)) => ExifColorSpace::AdobeRgb,
        (None, Some(CameraColorSpace::Uncalibrated)) => ExifColorSpace::Uncalibrated,
        (None, Some(CameraColorSpace::Srgb) | None) => ExifColorSpace::Srgb,
    }
}
