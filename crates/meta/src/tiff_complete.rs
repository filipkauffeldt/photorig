use std::collections::{HashSet, VecDeque};
use std::io::{Read, Seek};
use std::ops::Range;

use crate::capture_time::{Endian, read_u16, read_u32};
use crate::error::{MetaError, Result};
use crate::tiff::{
    ENTRY_BYTES, ENTRY_COUNT_BYTES, ENTRY_TYPE_POSITION, ENTRY_VALUE_COUNT_POSITION,
    ENTRY_VALUE_POSITION, Entry, FirstDirectory, HEADER_BYTES, INLINE_VALUE_BYTES, SHORT_TYPE,
    read_directory, read_exactly_at, type_bytes, value_range,
};

// TIFF 6.0 "StripOffsets", "TileOffsets" and "JPEGInterchangeFormat", each with its byte counts.
const IMAGE_DATA_TAGS: [(u16, u16); 3] = [
    (STRIP_OFFSETS_TAG, 0x0117),
    (0x0144, 0x0145),
    (0x0201, 0x0202),
];
// TIFF 6.0 §8 "Baseline Field Reference" and §21 "YCbCr Images": what sizes an uncompressed strip.
const IMAGE_WIDTH_TAG: u16 = 0x0100;
const IMAGE_LENGTH_TAG: u16 = 0x0101;
const BITS_PER_SAMPLE_TAG: u16 = 0x0102;
const COMPRESSION_TAG: u16 = 0x0103;
const PHOTOMETRIC_TAG: u16 = 0x0106;
const ROWS_PER_STRIP_TAG: u16 = 0x0116;
const PLANAR_CONFIGURATION_TAG: u16 = 0x011C;
const SUBSAMPLING_TAG: u16 = 0x0212;
const STRIP_OFFSETS_TAG: u16 = 0x0111;
const UNCOMPRESSED: u64 = 1;
const YCBCR: u64 = 6;
const SAMPLES_TOGETHER: u64 = 1;
// Two bytes a sample: subsampled, such a strip is as long as an unsubsampled one of single bytes.
const SIXTEEN_BITS: u64 = 16;
const YCBCR_SAMPLES: u64 = 3;
const SUBSAMPLING_FACTORS: [u64; 3] = [1, 2, 4];
// TIFF 6.0 §21 "YCbCrSubSampling": the default.
const DEFAULT_SUBSAMPLING: u64 = 2;
// Adobe PageMaker 6.0 TIFF technical notes, "SubIFDs": DNG keeps the raw image there.
const SUB_IFDS_TAG: u16 = 0x014A;
// Exif 2.32 §4.6.3: the "Exif IFD Pointer" and "GPS Info IFD Pointer".
const EXIF_AND_GPS_POINTER_TAGS: [u16; 2] = [0x8769, 0x8825];
const LONG_TYPE: u16 = 4;
const IFD_TYPE: u16 = 13;
// Camera and converter DNGs hold under ten directories and some thousands of strips or tiles, a
// TIFF one directory a page. These bound what a hostile file makes us read: a directory's table is
// up to 786 KB, so the count of directories alone would not.
const MOST_DIRECTORIES: usize = 4096;
const MOST_ENTRIES_IN_ALL: usize = 1 << 18;
const MOST_NUMBERS: u64 = 1 << 20;
// dcraw's and LibRaw's `parse_tiff_ifd` take more entries than this for no directory at all.
const MOST_ENTRIES: u16 = 512;

enum Named {
    SubDirectory(u64),
    NextDirectory(u64),
    // What it points at matters, but it names no image data and no directory we follow.
    ExifOrGps(u64),
}

impl Named {
    fn offset(&self) -> u64 {
        match *self {
            Self::SubDirectory(offset) | Self::NextDirectory(offset) | Self::ExifOrGps(offset) => {
                offset
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct PointedAt {
    pub(crate) image_data: Vec<Range<u64>>,
    // The directories after the first one and their values: the first one's are at hand.
    pub(crate) by_later_directories: Vec<Range<u64>>,
    pub(crate) names_the_first_directory: bool,
}

// Refuses a file cut off before the end of its values or image data, reading none of the latter.
pub(crate) fn what_a_whole_file_points_at(
    tiff: &mut (impl Read + Seek),
    first_directory: &FirstDirectory,
    length: u64,
) -> Result<PointedAt> {
    let mut pointed_at = PointedAt::default();
    let mut numbers_left = MOST_NUMBERS;
    let mut entries_left = MOST_ENTRIES_IN_ALL;
    let mut found = HashSet::from([first_directory.offset]);
    let mut pending = VecDeque::from([(first_directory.clone(), true)]);
    while let Some((directory, is_of_the_image)) = pending.pop_front() {
        entries_left = entries_left
            .checked_sub(directory.entries.len())
            .ok_or(MetaError::TiffDirectoryDamaged)?;
        refuse_values_past_the_end(&directory, length)?;
        if directory.offset != first_directory.offset {
            let later = &mut pointed_at.by_later_directories;
            later.push(directory.bytes());
            later.extend(values_of(&directory));
        }
        if !is_of_the_image {
            continue;
        }
        let image_data = image_data_of(tiff, &directory, &mut numbers_left)?;
        if image_data.iter().any(|range| range.end > length) {
            return Err(MetaError::FileIncomplete);
        }
        pointed_at.image_data.extend(image_data);
        for named in directories_named_by(tiff, &directory, &mut numbers_left)? {
            let (offset, is_of_the_image) = match named {
                Named::SubDirectory(offset) => (offset, true),
                Named::NextDirectory(offset) | Named::ExifOrGps(offset) => {
                    // why: phone apps leave junk there, which ExifTool and LibRaw ignore
                    if !starts_a_directory(tiff, directory.byte_order, offset)? {
                        continue;
                    }
                    (offset, matches!(named, Named::NextDirectory(_)))
                }
            };
            pointed_at.names_the_first_directory |=
                is_of_the_image && offset == first_directory.offset;
            if !found.insert(offset) {
                continue;
            }
            if found.len() > MOST_DIRECTORIES {
                return Err(MetaError::TiffDirectoryDamaged);
            }
            let named = read_directory(tiff, directory.byte_order, offset)?;
            pending.push_back((named.ok_or(MetaError::FileIncomplete)?, is_of_the_image));
        }
    }
    Ok(pointed_at)
}

fn values_of(directory: &FirstDirectory) -> impl Iterator<Item = Range<u64>> + '_ {
    directory
        .entries
        .iter()
        .filter_map(|entry| value_range(directory.byte_order, entry))
}

// Appending to such a file would fill the gap the value points at.
fn refuse_values_past_the_end(directory: &FirstDirectory, length: u64) -> Result<()> {
    let reaches_past_the_end = values_of(directory).any(|range| range.end > length);
    match reaches_past_the_end {
        true => Err(MetaError::FileIncomplete),
        false => Ok(()),
    }
}

fn image_data_of(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
    numbers_left: &mut u64,
) -> Result<Vec<Range<u64>>> {
    let mut image_data = Vec::new();
    for (offsets_tag, byte_counts_tag) in IMAGE_DATA_TAGS {
        let offsets = numbers_of(tiff, directory, offsets_tag, numbers_left)?;
        let mut byte_counts = numbers_of(tiff, directory, byte_counts_tag, numbers_left)?;
        if offsets_tag == STRIP_OFFSETS_TAG {
            cap_at_what_subsampling_needs(tiff, directory, &mut byte_counts, numbers_left)?;
        }
        image_data.extend(
            offsets
                .into_iter()
                .zip(byte_counts)
                .filter(|&(_, byte_count)| byte_count > 0)
                .map(|(offset, byte_count)| offset..offset + byte_count),
        );
    }
    Ok(image_data)
}

struct YcbcrStrips {
    width: u64,
    length: u64,
    rows_per_strip: u64,
    across: u64,
    down: u64,
}

impl YcbcrStrips {
    fn bytes_needed_of(&self, strip: u64, declared: u64) -> u64 {
        let rows_before = strip.saturating_mul(self.rows_per_strip);
        let rows = self.length.saturating_sub(rows_before);
        let rows = rows.min(self.rows_per_strip);
        let unsubsampled = self
            .width
            .saturating_mul(rows)
            .saturating_mul(YCBCR_SAMPLES);
        if unsubsampled == 0 || !declared.is_multiple_of(unsubsampled) {
            return declared;
        }
        // A data unit holds across × down luma samples and one of each chroma sample.
        let subsampled = self
            .width
            .div_ceil(self.across)
            .saturating_mul(rows.div_ceil(self.down))
            .saturating_mul(self.across * self.down + 2);
        declared.min(subsampled.saturating_mul(declared / unsubsampled))
    }
}

// why: Samsung phones declare a thumbnail's unsubsampled size and write only the subsampled one
fn cap_at_what_subsampling_needs(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
    byte_counts: &mut [u64],
    numbers_left: &mut u64,
) -> Result<()> {
    let Some(strips) = uncompressed_ycbcr_strips(tiff, directory, numbers_left)? else {
        return Ok(());
    };
    for (strip, byte_count) in (0..).zip(byte_counts) {
        *byte_count = strips.bytes_needed_of(strip, *byte_count);
    }
    Ok(())
}

fn uncompressed_ycbcr_strips(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
    numbers_left: &mut u64,
) -> Result<Option<YcbcrStrips>> {
    let mut numbers = |tag| numbers_of(tiff, directory, tag, numbers_left);
    let is_uncompressed_ycbcr = numbers(PHOTOMETRIC_TAG)?.first() == Some(&YCBCR)
        && numbers(COMPRESSION_TAG)?
            .first()
            .is_none_or(|&compression| compression == UNCOMPRESSED)
        && numbers(PLANAR_CONFIGURATION_TAG)?
            .first()
            .is_none_or(|&planar| planar == SAMPLES_TOGETHER);
    if !is_uncompressed_ycbcr {
        return Ok(None);
    }
    let bits = numbers(BITS_PER_SAMPLE_TAG)?;
    let subsampling = numbers(SUBSAMPLING_TAG)?;
    let across = subsampling.first().copied().unwrap_or(DEFAULT_SUBSAMPLING);
    let down = subsampling.get(1).copied().unwrap_or(DEFAULT_SUBSAMPLING);
    let width = numbers(IMAGE_WIDTH_TAG)?.first().copied();
    let length = numbers(IMAGE_LENGTH_TAG)?.first().copied();
    let rows_per_strip = numbers(ROWS_PER_STRIP_TAG)?.first().copied();
    // why: Samsung's BitsPerSample says 12 over single bytes, so only 16 is taken at its word
    let is_sizeable = !bits.contains(&SIXTEEN_BITS)
        && SUBSAMPLING_FACTORS.contains(&across)
        && SUBSAMPLING_FACTORS.contains(&down);
    Ok(width
        .zip(length)
        .filter(|_| is_sizeable)
        .map(|(width, length)| YcbcrStrips {
            width,
            length,
            rows_per_strip: rows_per_strip.unwrap_or(length),
            across,
            down,
        }))
}

// The SubIFDs, the next directory of the chain, EXIF and GPS; zero names none.
fn directories_named_by(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
    numbers_left: &mut u64,
) -> Result<Vec<Named>> {
    let sub_directories = numbers_of(tiff, directory, SUB_IFDS_TAG, numbers_left)?;
    let next = read_u32(&directory.next_offset, directory.byte_order, 0).map(u64::from);
    let mut named: Vec<Named> = sub_directories
        .into_iter()
        .map(Named::SubDirectory)
        .chain(next.map(Named::NextDirectory))
        .collect();
    for tag in EXIF_AND_GPS_POINTER_TAGS {
        let pointed_to = numbers_of(tiff, directory, tag, numbers_left)?;
        named.extend(pointed_to.into_iter().map(Named::ExifOrGps));
    }
    named.retain(|named| named.offset() >= HEADER_BYTES);
    Ok(named)
}

// Judged by the entry count and first entry alone, so a directory cut off further on still is one.
fn starts_a_directory(
    tiff: &mut (impl Read + Seek),
    byte_order: Endian,
    offset: u64,
) -> Result<bool> {
    let start_bytes = ENTRY_COUNT_BYTES + ENTRY_BYTES as u64;
    let start = read_exactly_at(tiff, offset, start_bytes)?.ok_or(MetaError::FileIncomplete)?;
    let count = read_u16(&start, byte_order, 0).unwrap_or_default();
    let first_type = read_u16(
        &start,
        byte_order,
        ENTRY_COUNT_BYTES as usize + ENTRY_TYPE_POSITION,
    );
    let has_a_plausible_count = (1..=MOST_ENTRIES).contains(&count);
    Ok(has_a_plausible_count && first_type.and_then(type_bytes).is_some())
}

fn numbers_of(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
    tag: u16,
    numbers_left: &mut u64,
) -> Result<Vec<u64>> {
    let Some(entry) = directory.entry(tag) else {
        return Ok(Vec::new());
    };
    let byte_order = directory.byte_order;
    let type_code = read_u16(entry, byte_order, ENTRY_TYPE_POSITION)
        .filter(|&type_code| matches!(type_code, SHORT_TYPE | LONG_TYPE | IFD_TYPE))
        .ok_or(MetaError::TiffDirectoryDamaged)?;
    let count = read_u32(entry, byte_order, ENTRY_VALUE_COUNT_POSITION)
        .map(u64::from)
        .ok_or(MetaError::TiffDirectoryDamaged)?;
    *numbers_left = numbers_left
        .checked_sub(count)
        .ok_or(MetaError::TiffDirectoryDamaged)?;
    let bytes_each = type_bytes(type_code).ok_or(MetaError::TiffDirectoryDamaged)?;
    let bytes = value_bytes(tiff, directory, entry, count * bytes_each)?;
    Ok(bytes
        .chunks_exact(bytes_each as usize)
        .filter_map(|number| match type_code {
            SHORT_TYPE => read_u16(number, byte_order, 0).map(u64::from),
            _ => read_u32(number, byte_order, 0).map(u64::from),
        })
        .collect())
}

fn value_bytes(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
    entry: &Entry,
    length: u64,
) -> Result<Vec<u8>> {
    let bytes = match length <= INLINE_VALUE_BYTES {
        true => entry
            .get(ENTRY_VALUE_POSITION..ENTRY_VALUE_POSITION + length as usize)
            .map(<[u8]>::to_vec),
        false => match read_u32(entry, directory.byte_order, ENTRY_VALUE_POSITION) {
            Some(offset) => read_exactly_at(tiff, u64::from(offset), length)?,
            None => None,
        },
    };
    bytes.ok_or(MetaError::FileIncomplete)
}

#[cfg(test)]
#[path = "tiff_complete_tests.rs"]
mod tests;
