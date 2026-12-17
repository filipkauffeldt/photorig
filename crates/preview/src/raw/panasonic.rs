use super::maker_note::MakerNote;
use super::previews::jpeg_preview_spanning;
use super::{Preview, PreviewKind};
use crate::Result;
use crate::tiff::{Ifd, Source, Tiff};

// DC-GH5 and DC-S5 RW2 samples.
const JPG_FROM_RAW: u16 = 0x002E;
const SENSOR_TOP_BORDER: u16 = 0x0004;
const SENSOR_LEFT_BORDER: u16 = 0x0005;
const SENSOR_BOTTOM_BORDER: u16 = 0x0006;
const SENSOR_RIGHT_BORDER: u16 = 0x0007;

const LENS_TYPE: u16 = 0x0051;

pub(super) fn read_jpg_from_raw(
    source: &mut impl Source,
    main_ifd: &Ifd,
) -> Result<Option<Preview>> {
    let Some(entry) = main_ifd
        .entry(JPG_FROM_RAW)
        .filter(|entry| entry.holds_bytes())
    else {
        return Ok(None);
    };
    jpeg_preview_spanning(
        source,
        PreviewKind::JpgFromRawTag,
        entry.value_position,
        entry.byte_length(),
    )
}

pub(super) fn read_sensor_crop_size(
    source: &mut impl Source,
    tiff: Tiff,
    main_ifd: &Ifd,
) -> Result<Option<(u32, u32)>> {
    let mut border = |tag| tiff.first_unsigned_value(source, main_ifd, tag);
    let top = border(SENSOR_TOP_BORDER)?;
    let left = border(SENSOR_LEFT_BORDER)?;
    let bottom = border(SENSOR_BOTTOM_BORDER)?;
    let right = border(SENSOR_RIGHT_BORDER)?;
    let width = right
        .zip(left)
        .and_then(|(right, left)| right.checked_sub(left));
    let height = bottom
        .zip(top)
        .and_then(|(bottom, top)| bottom.checked_sub(top));
    Ok(width.zip(height))
}

pub(super) fn read_lens(source: &mut impl Source, note: &MakerNote) -> Result<Option<String>> {
    note.tiff.read_text(source, &note.ifd, LENS_TYPE)
}
