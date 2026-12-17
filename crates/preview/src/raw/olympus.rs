use super::maker_note::MakerNote;
use super::previews::{JpegTags, read_jpeg_preview_at};
use super::{Preview, PreviewKind};
use crate::Result;
use crate::tiff::{Ifd, Source, none_if_damaged};

// Olympus E-M1 ORF samples.
const CAMERA_SETTINGS: u16 = 0x2020;
const IMAGE_PROCESSING: u16 = 0x2040;
const PREVIEW_IMAGE_VALID: u16 = 0x0100;
const PREVIEW_IMAGE_OFFSET_TAG: u16 = 0x0101;
const PREVIEW_IMAGE_LENGTH_TAG: u16 = 0x0102;
const PREVIEW_IMAGE_TAGS: JpegTags = JpegTags {
    offset: PREVIEW_IMAGE_OFFSET_TAG,
    length: PREVIEW_IMAGE_LENGTH_TAG,
};
const CROP_WIDTH: u16 = 0x0614;
const CROP_HEIGHT: u16 = 0x0615;
const COLOR_SPACE: u16 = 0x0507;

pub(super) fn read_preview(source: &mut impl Source, note: &MakerNote) -> Result<Option<Preview>> {
    let Some(camera_settings) = read_section(source, note, CAMERA_SETTINGS)? else {
        return Ok(None);
    };
    let validity = note
        .tiff
        .first_unsigned_value(source, &camera_settings, PREVIEW_IMAGE_VALID)?;
    if validity == Some(0) {
        return Ok(None);
    }
    read_jpeg_preview_at(
        source,
        note.tiff,
        &camera_settings,
        PreviewKind::MakerNotePreview,
        PREVIEW_IMAGE_TAGS,
    )
}

pub(super) fn read_crop_size(
    source: &mut impl Source,
    note: &MakerNote,
) -> Result<Option<(u32, u32)>> {
    let Some(image_processing) = read_section(source, note, IMAGE_PROCESSING)? else {
        return Ok(None);
    };
    let width = note
        .tiff
        .first_unsigned_value(source, &image_processing, CROP_WIDTH)?;
    let height = note
        .tiff
        .first_unsigned_value(source, &image_processing, CROP_HEIGHT)?;
    Ok(width.zip(height))
}

pub(super) fn read_color_space_code(
    source: &mut impl Source,
    note: &MakerNote,
) -> Result<Option<u32>> {
    let Some(camera_settings) = read_section(source, note, CAMERA_SETTINGS)? else {
        return Ok(None);
    };
    note.tiff
        .first_unsigned_value(source, &camera_settings, COLOR_SPACE)
}

fn read_section(source: &mut impl Source, note: &MakerNote, tag: u16) -> Result<Option<Ifd>> {
    let Some(section_offset) = note.tiff.sub_ifd_offset(source, &note.ifd, tag)? else {
        return Ok(None);
    };
    none_if_damaged(note.tiff.read_ifd(source, section_offset))
}
