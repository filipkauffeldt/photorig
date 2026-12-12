use std::borrow::Cow;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use chrono::NaiveDateTime;
use photorig_meta::{
    ExifByteOrder, ExifColorSpace, ExifFacts, adobe_rgb_1998_compatible_profile, encode_exif_tiff,
    icc_profile_is_srgb, read_jpeg_segments, sidecar_capture_time,
};
use photorig_preview::{CameraColorSpace, Preview, PreviewFormat, RawFile, RawInfo};

use super::error::SendError;
use crate::build_info::VERSION;
use crate::facts::is_jpeg;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SourceFacts {
    pub(crate) info: RawInfo,
    pub(crate) capture_time: Option<NaiveDateTime>,
    pub(crate) icc_profile: Option<Vec<u8>>,
}

pub(crate) fn read_source_facts(source: &Path) -> Result<SourceFacts, SendError> {
    match is_jpeg(source) {
        true => read_jpeg_source_facts(source),
        false => read_raw_source_facts(source),
    }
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
        SendError::metadata_unusable(source, format!("its JPEG header is damaged: {failure}"))
    })?;
    let info = match header.exif_tiff() {
        Some(tiff) => RawInfo::from_bytes(tiff).map_err(|failure| {
            SendError::metadata_unusable(source, format!("its Exif block is damaged: {failure}"))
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
                    format!("the preview inside it has a damaged JPEG header: {failure}"),
                )
            })?
            .icc_profile(),
        None => None,
    };
    Ok(SourceFacts {
        capture_time: sidecar_capture_time(source).or(info.capture_time),
        info,
        icc_profile,
    })
}

pub(super) fn profile_to_embed(facts: &SourceFacts) -> Option<Cow<'_, [u8]>> {
    match (&facts.icc_profile, facts.info.color_space) {
        (Some(profile), _) => Some(Cow::Borrowed(profile)),
        (None, Some(CameraColorSpace::AdobeRgb)) => {
            Some(Cow::Owned(adobe_rgb_1998_compatible_profile()))
        }
        (None, _) => None,
    }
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
