use super::in_camera_rating::read_xmp_rating;
use super::jpeg_markers::find_xmp_in_jpeg;
use super::pixel_size::plausible;
use super::previews::{jpeg_preview_spanning, sort_smallest_first_without_duplicates};
use super::{Preview, PreviewKind, RawInfo, read_exif_of_jpeg};
use crate::Result;
use crate::tiff::{Source, none_if_damaged};

// The RAF header is big-endian: magic, then at fixed positions the offset and length of a
// camera-made JPEG and of a tag directory. Read from X-T1, X-T2, X-T3, X-T5, X-H2S, X100VI and
// GFX50S II samples.
const MAGIC: &[u8; 16] = b"FUJIFILMCCD-RAW ";
const JPEG_RANGE_POSITION: u64 = 84;
const DIRECTORY_RANGE_POSITION: u64 = 92;
// The directory is a u32 entry count, then per entry a u16 tag, a u16 length and the value.
const ENTRY_COUNT_BYTES: u64 = 4;
const ENTRY_HEADER_BYTES: u64 = 4;
// The samples hold 10 to 16 entries.
const MAX_DIRECTORY_ENTRIES: u32 = 256;
// RawImageCroppedSize, height then width: https://exiftool.org/TagNames/FujiFilm.html#RAF
const RAW_IMAGE_CROPPED_SIZE: u16 = 0x0111;
// Camera sizes round a nominal aspect ratio to whole pixel blocks, well within one percent.
const SAME_PROPORTIONS_TOLERANCE_PERCENT: u64 = 1;

#[derive(Clone, Copy)]
struct FileRange {
    start: u64,
    length: u64,
}

pub(super) fn is_fujifilm_raf(source: &mut impl Source) -> Result<bool> {
    let mut first_bytes = [0; MAGIC.len()];
    if !source.contains(0, first_bytes.len() as u64) {
        return Ok(false);
    }
    source.read_at(0, &mut first_bytes)?;
    Ok(&first_bytes == MAGIC)
}

pub(super) fn read_fujifilm_raf(source: &mut impl Source) -> Result<RawInfo> {
    let jpeg = read_header_range(source, JPEG_RANGE_POSITION)?;
    let full_jpeg = read_full_jpeg_preview(source, jpeg)?;
    let exif = read_exif_of_jpeg(source, jpeg.start, jpeg.length)?.unwrap_or_default();
    let jpeg_size = full_jpeg.map(|full| (full.width, full.height));
    let directory_size = read_cropped_size(source)?;
    let xmp_packet = none_if_damaged(find_xmp_in_jpeg(source, jpeg.start, jpeg.length))?;
    let xmp_rating = read_xmp_rating(source, xmp_packet.flatten())?;
    let mut previews = exif.previews.clone();
    previews.extend(full_jpeg);
    sort_smallest_first_without_duplicates(&mut previews);
    Ok(RawInfo {
        // The Exif pixel dimensions describe the embedded JPEG, which older bodies store small.
        pixel_size: photo_size(directory_size, jpeg_size),
        previews,
        in_camera_rating: xmp_rating.or(exif.in_camera_rating),
        ..exif
    })
}

fn read_header_range(source: &mut impl Source, position: u64) -> Result<FileRange> {
    let start = read_u32(source, position)?;
    let length = read_u32(source, position + size_of::<u32>() as u64)?;
    Ok(FileRange {
        start: u64::from(start),
        length: u64::from(length),
    })
}

fn read_u32(source: &mut impl Source, position: u64) -> Result<u32> {
    let mut value = [0; size_of::<u32>()];
    source.read_at(position, &mut value)?;
    Ok(u32::from_be_bytes(value))
}

fn read_full_jpeg_preview(source: &mut impl Source, jpeg: FileRange) -> Result<Option<Preview>> {
    jpeg_preview_spanning(source, PreviewKind::RafHeaderJpeg, jpeg.start, jpeg.length)
}

fn read_cropped_size(source: &mut impl Source) -> Result<Option<(u32, u32)>> {
    let directory = read_header_range(source, DIRECTORY_RANGE_POSITION)?;
    let value = none_if_damaged(find_directory_value(
        source,
        directory,
        RAW_IMAGE_CROPPED_SIZE,
    ))?;
    let size = value
        .flatten()
        .map(|[height_high, height_low, width_high, width_low]| {
            let width = u16::from_be_bytes([width_high, width_low]);
            let height = u16::from_be_bytes([height_high, height_low]);
            (u32::from(width), u32::from(height))
        });
    Ok(plausible(size))
}

fn photo_size(
    directory_size: Option<(u32, u32)>,
    jpeg_size: Option<(u32, u32)>,
) -> Option<(u32, u32)> {
    match (directory_size, jpeg_size) {
        (Some(directory_size), Some(jpeg_size)) => {
            Some(largest_area_with_proportions_of(jpeg_size, directory_size))
        }
        _ => directory_size.or(jpeg_size),
    }
}

// Whether an in-camera aspect crop such as 16:9 narrows the directory's size is unknown, but the
// camera's own JPEG always shows it.
fn largest_area_with_proportions_of(
    (jpeg_width, jpeg_height): (u32, u32),
    (width, height): (u32, u32),
) -> (u32, u32) {
    let width_across = u64::from(width) * u64::from(jpeg_height);
    let height_across = u64::from(height) * u64::from(jpeg_width);
    if width_across.abs_diff(height_across) * 100
        <= height_across * SAME_PROPORTIONS_TOLERANCE_PERCENT
    {
        return (width, height);
    }
    let rounded_share = |across: u64, jpeg_edge: u32| {
        let jpeg_edge = u64::from(jpeg_edge);
        ((across + jpeg_edge / 2) / jpeg_edge).max(1) as u32
    };
    match width_across > height_across {
        true => (rounded_share(height_across, jpeg_height), height),
        false => (width, rounded_share(width_across, jpeg_width)),
    }
}

fn find_directory_value<const VALUE_BYTES: usize>(
    source: &mut impl Source,
    directory: FileRange,
    wanted_tag: u16,
) -> Result<Option<[u8; VALUE_BYTES]>> {
    let directory_end = directory.start + directory.length;
    let entry_count = read_u32(source, directory.start)?.min(MAX_DIRECTORY_ENTRIES);
    let mut entry_start = directory.start + ENTRY_COUNT_BYTES;
    for _ in 0..entry_count {
        let mut entry_header = [0; ENTRY_HEADER_BYTES as usize];
        source.read_at(entry_start, &mut entry_header)?;
        let [tag_high, tag_low, length_high, length_low] = entry_header;
        let value_start = entry_start + ENTRY_HEADER_BYTES;
        let value_length = u16::from_be_bytes([length_high, length_low]);
        let value_end = value_start + u64::from(value_length);
        if value_end > directory_end {
            break;
        }
        if u16::from_be_bytes([tag_high, tag_low]) == wanted_tag {
            if usize::from(value_length) != VALUE_BYTES {
                break;
            }
            let mut value = [0; VALUE_BYTES];
            source.read_at(value_start, &mut value)?;
            return Ok(Some(value));
        }
        entry_start = value_end;
    }
    Ok(None)
}
