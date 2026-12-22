use super::jpeg_markers::{open_mpf_in_jpeg, read_jpeg_frame_size};
use super::{Preview, PreviewFormat, PreviewKind};
use crate::Result;
use crate::tiff::{ByteOrder, Source, Tiff, TiffHeader, none_if_damaged};

// CIPA DC-007 §5.2.3: MP Index IFD tags.
const NUMBER_OF_IMAGES: u16 = 0xB001;
const MP_ENTRY: u16 = 0xB002;
// CIPA DC-007 §5.2.3.3 Table 4: an MP Entry is attributes, size, offset and two dependent image numbers.
const MP_ENTRY_BYTES: usize = 16;
const ATTRIBUTES_WORD: usize = 0;
const SIZE_WORD: usize = 1;
const OFFSET_WORD: usize = 2;
const WORD_BYTES: usize = 4;
const MAX_MP_ENTRIES: u64 = 32;
// CIPA DC-007 Table 4: bits 26-24 hold the image data format (0 is JPEG), bits 23-0 the MP type code.
const IMAGE_FORMAT_MASK: u32 = 0x0700_0000;
const JPEG_IMAGE_FORMAT: u32 = 0;
const MP_TYPE_MASK: u32 = 0x00FF_FFFF;
const UNDEFINED_TYPE: u32 = 0x00_0000;
const LARGE_THUMBNAIL_VGA_TYPE: u32 = 0x01_0001;
const LARGE_THUMBNAIL_FULL_HD_TYPE: u32 = 0x01_0002;
// Cameras round the preview size differently; a bigger deviation means a cropped or letterboxed picture.
const MAX_ASPECT_DEVIATION_DIVISOR: u64 = 50;

pub(super) struct MpEntry {
    attributes: u32,
    pub(super) byte_length: u32,
    pub(super) offset_from_mpf_header: u32,
}

impl MpEntry {
    fn parse(entry_bytes: &[u8; MP_ENTRY_BYTES], byte_order: ByteOrder) -> Self {
        let word = |word_index: usize| byte_order.u32(word_bytes(entry_bytes, word_index));
        Self {
            attributes: word(ATTRIBUTES_WORD),
            byte_length: word(SIZE_WORD),
            offset_from_mpf_header: word(OFFSET_WORD),
        }
    }

    fn is_secondary_jpeg_preview(&self) -> bool {
        let is_primary = self.offset_from_mpf_header == 0;
        let is_jpeg = self.attributes & IMAGE_FORMAT_MASK == JPEG_IMAGE_FORMAT;
        let is_preview_type = matches!(
            self.attributes & MP_TYPE_MASK,
            UNDEFINED_TYPE | LARGE_THUMBNAIL_VGA_TYPE | LARGE_THUMBNAIL_FULL_HD_TYPE
        );
        !is_primary && is_jpeg && is_preview_type
    }
}

pub(super) fn find_covering_preview(
    source: &mut impl Source,
    min_long_edge: u32,
) -> Result<Option<Preview>> {
    let jpeg_length = source.byte_length();
    let Some(mpf_header) = open_mpf_in_jpeg(source, 0, jpeg_length)? else {
        return Ok(None);
    };
    let primary_size = read_jpeg_frame_size(source, 0, jpeg_length)?;
    let mut previews = Vec::new();
    let entries = read_mp_entries(source, &mpf_header)?;
    for entry in entries
        .iter()
        .filter(|entry| entry.is_secondary_jpeg_preview())
    {
        let located = none_if_damaged(locate_preview(source, &mpf_header.tiff, entry))?;
        previews.extend(
            located
                .flatten()
                .filter(|preview| is_smaller_view_of(preview, primary_size)),
        );
    }
    Ok(smallest_covering(previews, min_long_edge))
}

pub(super) fn read_mp_entries(
    source: &mut impl Source,
    mpf_header: &TiffHeader,
) -> Result<Vec<MpEntry>> {
    let tiff = &mpf_header.tiff;
    let index_ifd = tiff.read_ifd(source, mpf_header.first_ifd_offset)?;
    let longest_accepted = MAX_MP_ENTRIES * MP_ENTRY_BYTES as u64;
    let Some(entry_bytes) = tiff.read_bytes(source, &index_ifd, MP_ENTRY, longest_accepted)? else {
        return Ok(Vec::new());
    };
    let declared_image_count = tiff.first_unsigned_value(source, &index_ifd, NUMBER_OF_IMAGES)?;
    let image_count = declared_image_count.map_or(usize::MAX, |count| count as usize);
    Ok(entry_bytes
        .as_chunks::<MP_ENTRY_BYTES>()
        .0
        .iter()
        .take(image_count)
        .map(|entry_bytes| MpEntry::parse(entry_bytes, tiff.byte_order))
        .collect())
}

fn locate_preview(
    source: &mut impl Source,
    mpf_header: &Tiff,
    entry: &MpEntry,
) -> Result<Option<Preview>> {
    let Some(file_offset) = mpf_header
        .base
        .checked_add(u64::from(entry.offset_from_mpf_header))
    else {
        return Ok(None);
    };
    let byte_length = u64::from(entry.byte_length);
    if !source.contains(file_offset, byte_length) {
        return Ok(None);
    }
    let (width, height) = read_jpeg_frame_size(source, file_offset, byte_length)?;
    Ok(Some(Preview {
        kind: PreviewKind::MultiPictureThumbnail,
        format: PreviewFormat::Jpeg,
        file_offset,
        byte_length,
        width,
        height,
    }))
}

fn is_smaller_view_of(preview: &Preview, primary_size: (u32, u32)) -> bool {
    let (primary_width, primary_height) = primary_size;
    let is_smaller = preview.long_edge() < primary_width.max(primary_height);
    let width_ratio = u64::from(preview.width) * u64::from(primary_height);
    let height_ratio = u64::from(preview.height) * u64::from(primary_width);
    let deviation = width_ratio.abs_diff(height_ratio);
    is_smaller && deviation * MAX_ASPECT_DEVIATION_DIVISOR <= width_ratio.max(height_ratio)
}

fn smallest_covering(previews: Vec<Preview>, min_long_edge: u32) -> Option<Preview> {
    previews
        .into_iter()
        .filter(|preview| preview.long_edge() >= min_long_edge)
        .min_by_key(|preview| (preview.long_edge(), preview.byte_length))
}

fn word_bytes(entry_bytes: &[u8; MP_ENTRY_BYTES], word_index: usize) -> [u8; WORD_BYTES] {
    let start = word_index * WORD_BYTES;
    let mut word = [0; WORD_BYTES];
    word.copy_from_slice(&entry_bytes[start..start + WORD_BYTES]);
    word
}
