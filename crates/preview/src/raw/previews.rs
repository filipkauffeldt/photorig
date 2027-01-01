use std::collections::HashSet;

use super::jpeg_markers::read_jpeg_frame_size;
use super::maker_note::VendorNote;
use super::{
    Directories, Preview, PreviewFormat, PreviewKind, nikon, olympus, panasonic, pentax, tag,
};
use crate::Result;
use crate::tiff::{Ifd, Magic, Source, Tiff, none_if_damaged};

const MAX_VISITED_IFDS: usize = 32;
// TIFF 6.0: Compression 1 uncompressed, 6 old-style JPEG, 7 JPEG (Tech Note 2); Photometric 1/2/6.
const UNCOMPRESSED: u32 = 1;
const OLD_STYLE_JPEG: u32 = 6;
const JPEG: u32 = 7;
const BLACK_IS_ZERO: u32 = 1;
const RGB: u32 = 2;
const Y_CB_CR: u32 = 6;
const BYTES_PER_RGB_PIXEL: u64 = 3;
const RGB_SAMPLES_PER_PIXEL: u32 = 3;
const EIGHT_BITS_PER_SAMPLE: u32 = 8;

#[derive(Debug, Clone, Copy)]
pub(super) struct JpegTags {
    pub(super) offset: u16,
    pub(super) length: u16,
}

pub(super) const STANDARD_JPEG_TAGS: JpegTags = JpegTags {
    offset: tag::JPEG_OFFSET,
    length: tag::JPEG_LENGTH,
};

pub(super) fn read_previews(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Vec<Preview>> {
    let mut previews = read_vendor_note_previews(source, directories.vendor_note.as_ref())?;
    previews.extend(read_ifd_tree_previews(source, directories)?);
    previews.extend(read_jpg_from_raw_tag(source, directories)?);
    sort_smallest_first_without_duplicates(&mut previews);
    Ok(previews)
}

pub(super) fn read_previews_in_ifd(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
) -> Result<Vec<Preview>> {
    let tagged_jpeg = read_jpeg_preview_at(source, tiff, ifd, kind, STANDARD_JPEG_TAGS)?;
    let strip_jpeg = read_strip_jpeg_preview(source, tiff, ifd, kind)?;
    let rgb_preview = read_uncompressed_rgb_preview(source, tiff, ifd, kind)?;
    Ok([tagged_jpeg, strip_jpeg, rgb_preview]
        .into_iter()
        .flatten()
        .collect())
}

pub(super) fn read_jpeg_preview_at(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
    tags: JpegTags,
) -> Result<Option<Preview>> {
    let relative_offset = tiff.first_unsigned_value(source, ifd, tags.offset)?;
    let stored_length = tiff.first_unsigned_value(source, ifd, tags.length)?;
    let (Some(relative_offset), Some(stored_length)) = (relative_offset, stored_length) else {
        return Ok(None);
    };
    let file_offset = tiff.base + u64::from(relative_offset);
    jpeg_preview_spanning(source, kind, file_offset, u64::from(stored_length))
}

pub(super) fn jpeg_preview_spanning(
    source: &mut impl Source,
    kind: PreviewKind,
    file_offset: u64,
    byte_length: u64,
) -> Result<Option<Preview>> {
    if !source.contains(file_offset, byte_length) {
        return Ok(None);
    }
    let frame_size = none_if_damaged(read_jpeg_frame_size(source, file_offset, byte_length))?;
    Ok(frame_size.map(|(width, height)| Preview {
        kind,
        format: PreviewFormat::Jpeg,
        file_offset,
        byte_length,
        width,
        height,
    }))
}

fn read_vendor_note_previews(
    source: &mut impl Source,
    vendor_note: Option<&VendorNote>,
) -> Result<Vec<Preview>> {
    match vendor_note {
        Some(VendorNote::Nikon(note)) => nikon::read_preview_ifd(source, note),
        Some(VendorNote::Olympus(note)) => {
            Ok(olympus::read_preview(source, note)?.into_iter().collect())
        }
        Some(VendorNote::Pentax(note)) => {
            Ok(pentax::read_preview(source, note)?.into_iter().collect())
        }
        Some(
            VendorNote::Panasonic(_)
            | VendorNote::Canon(_)
            | VendorNote::Sony(_)
            | VendorNote::Fujifilm(_),
        )
        | None => Ok(Vec::new()),
    }
}

pub(super) fn read_jpg_from_raw_tag(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<Preview>> {
    match directories.magic {
        Magic::PanasonicRw2 => panasonic::read_jpg_from_raw(source, &directories.main_ifd),
        Magic::Tiff | Magic::OlympusOrf => Ok(None),
    }
}

fn read_ifd_tree_previews(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Vec<Preview>> {
    let Directories {
        tiff,
        main_ifd_offset,
        main_ifd,
        ..
    } = directories;
    let main_kind = PreviewKind::ChainedIfdThumbnail;
    let mut unvisited = linked_ifds(source, *tiff, main_ifd, main_kind)?;
    let mut previews = read_previews_in_ifd(source, *tiff, main_ifd, main_kind)?;
    let mut visited = HashSet::from([*main_ifd_offset]);
    while let Some((ifd_offset, kind)) = unvisited.pop() {
        if visited.len() >= MAX_VISITED_IFDS || !visited.insert(ifd_offset) {
            continue;
        }
        let Some(ifd) = none_if_damaged(tiff.read_ifd(source, ifd_offset))? else {
            continue;
        };
        unvisited.extend(linked_ifds(source, *tiff, &ifd, kind)?);
        previews.extend(read_previews_in_ifd(source, *tiff, &ifd, kind)?);
    }
    Ok(previews)
}

fn linked_ifds(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    chain_kind: PreviewKind,
) -> Result<Vec<(u32, PreviewKind)>> {
    let mut linked = Vec::new();
    if ifd.next_ifd_offset != 0 {
        linked.push((ifd.next_ifd_offset, chain_kind));
    }
    if let Some(entry) = ifd.entry(tag::SUB_IFDS)
        && let Some(offsets) = none_if_damaged(tiff.read_unsigned_values(source, entry))?
    {
        linked.extend(
            offsets
                .into_iter()
                .map(|offset| (offset, PreviewKind::SubIfdPreview)),
        );
    }
    Ok(linked)
}

pub(super) fn sort_smallest_first_without_duplicates(previews: &mut Vec<Preview>) {
    previews.sort_by_key(|preview| (preview.long_edge(), preview.byte_length));
    previews.dedup_by_key(|preview| preview.file_offset);
}

fn read_strip_jpeg_preview(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
) -> Result<Option<Preview>> {
    if !describes_single_strip_jpeg(source, tiff, ifd)? {
        return Ok(None);
    }
    let strip_offset = tiff.first_unsigned_value(source, ifd, tag::STRIP_OFFSETS)?;
    let strip_length = tiff.first_unsigned_value(source, ifd, tag::STRIP_BYTE_COUNTS)?;
    let (Some(strip_offset), Some(strip_length)) = (strip_offset, strip_length) else {
        return Ok(None);
    };
    let file_offset = tiff.base + u64::from(strip_offset);
    jpeg_preview_spanning(source, kind, file_offset, u64::from(strip_length))
}

fn describes_single_strip_jpeg(source: &mut impl Source, tiff: Tiff, ifd: &Ifd) -> Result<bool> {
    let compression = tiff.first_unsigned_value(source, ifd, tag::COMPRESSION)?;
    let photometric = tiff.first_unsigned_value(source, ifd, tag::PHOTOMETRIC)?;
    let is_jpeg = matches!(compression, Some(OLD_STYLE_JPEG | JPEG));
    let is_viewable = matches!(photometric, None | Some(BLACK_IS_ZERO | RGB | Y_CB_CR));
    Ok(is_jpeg && is_viewable && is_stored_in_one_strip(ifd))
}

fn is_stored_in_one_strip(ifd: &Ifd) -> bool {
    ifd.entry(tag::STRIP_OFFSETS)
        .is_some_and(|entry| entry.holds_one_value())
}

fn read_uncompressed_rgb_preview(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
) -> Result<Option<Preview>> {
    if !describes_single_strip_8_bit_rgb(source, tiff, ifd)? {
        return Ok(None);
    }
    let width = tiff.first_unsigned_value(source, ifd, tag::IMAGE_WIDTH)?;
    let height = tiff.first_unsigned_value(source, ifd, tag::IMAGE_HEIGHT)?;
    let strip_offset = tiff.first_unsigned_value(source, ifd, tag::STRIP_OFFSETS)?;
    let strip_length = tiff.first_unsigned_value(source, ifd, tag::STRIP_BYTE_COUNTS)?;
    let (Some(width), Some(height), Some(strip_offset), Some(strip_length)) =
        (width, height, strip_offset, strip_length)
    else {
        return Ok(None);
    };
    let preview = Preview {
        kind,
        format: PreviewFormat::UncompressedRgb,
        file_offset: tiff.base + u64::from(strip_offset),
        byte_length: u64::from(strip_length),
        width,
        height,
    };
    Ok(holds_all_its_pixels(source, &preview).then_some(preview))
}

fn describes_single_strip_8_bit_rgb(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
) -> Result<bool> {
    let required_values = [
        (tag::COMPRESSION, UNCOMPRESSED),
        (tag::PHOTOMETRIC, RGB),
        (tag::SAMPLES_PER_PIXEL, RGB_SAMPLES_PER_PIXEL),
        (tag::BITS_PER_SAMPLE, EIGHT_BITS_PER_SAMPLE),
    ];
    for (required_tag, required_value) in required_values {
        if tiff.first_unsigned_value(source, ifd, required_tag)? != Some(required_value) {
            return Ok(false);
        }
    }
    Ok(is_stored_in_one_strip(ifd))
}

fn holds_all_its_pixels(source: &impl Source, preview: &Preview) -> bool {
    let Some(pixel_bytes) = rgb_pixel_byte_length(preview) else {
        return false;
    };
    pixel_bytes > 0
        && pixel_bytes <= preview.byte_length
        && source.contains(preview.file_offset, preview.byte_length)
}

fn rgb_pixel_byte_length(preview: &Preview) -> Option<u64> {
    u64::from(preview.width)
        .checked_mul(u64::from(preview.height))?
        .checked_mul(BYTES_PER_RGB_PIXEL)
}
