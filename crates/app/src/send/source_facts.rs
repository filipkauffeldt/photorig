use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use chrono::NaiveDateTime;
use photorig_meta::{
    ExifByteOrder, ExifColorSpace, ExifFacts, JpegSegments, encode_exif_tiff, icc_profile_is_srgb,
    read_jpeg_segments, sidecar_capture_time,
};
use photorig_preview::{Preview, PreviewFormat, RawFile, RawInfo};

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
    Ok(match read_jpeg_segments(BufReader::new(file)) {
        Ok(header) => facts_in_jpeg_header(&header),
        Err(_) => SourceFacts::default(),
    })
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
    Ok(facts_of_raw(source, file.info, preview_bytes.as_deref()))
}

fn is_jpeg_preview(preview: &Preview) -> bool {
    preview.format == PreviewFormat::Jpeg
}

pub(super) fn largest_embedded_preview(info: &RawInfo) -> Option<Preview> {
    info.full_jpeg().or(info.previews.last()).copied()
}

pub(super) fn facts_in_jpeg_header(header: &JpegSegments) -> SourceFacts {
    let info = header
        .exif_tiff()
        .and_then(|tiff| RawInfo::from_bytes(tiff).ok())
        .unwrap_or_default();
    SourceFacts {
        capture_time: info.capture_time,
        info,
        icc_profile: header.icc_profile(),
    }
}

pub(super) fn facts_of_raw(
    source: &Path,
    info: RawInfo,
    largest_preview_jpeg: Option<&[u8]>,
) -> SourceFacts {
    let icc_profile = largest_preview_jpeg
        .and_then(|bytes| read_jpeg_segments(bytes).ok())
        .and_then(|header| header.icc_profile());
    SourceFacts {
        capture_time: sidecar_capture_time(source).or(info.capture_time),
        info,
        icc_profile,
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
        color_space: color_space_of(facts.icc_profile.as_deref()),
        gps: info.gps,
    }
}

fn color_space_of(icc_profile: Option<&[u8]>) -> ExifColorSpace {
    match icc_profile {
        Some(profile) if !icc_profile_is_srgb(profile) => ExifColorSpace::Uncalibrated,
        _ => ExifColorSpace::Srgb,
    }
}
