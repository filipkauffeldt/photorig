use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom};

use super::jpeg_markers::{END_OF_IMAGE, MARKER_PREFIX, START_OF_IMAGE, open_mpf_in_jpeg};
use super::mpf::read_mp_entries;
use super::tag;
use crate::tiff::{Ifd, PagedSource, Source, Tiff, none_if_damaged};
use crate::{Error, Result};

const SCAN_CHUNK_BYTES: usize = 64 * 1024;
// ITU-T T.81 B.1.1.3: the codes after 0xFF that start no segment are the stuffed zero of
// entropy-coded data, TEM and the restart markers.
const STUFFED_ZERO: u8 = 0x00;
const TEMPORARY: u8 = 0x01;
const FIRST_RESTART: u8 = 0xD0;
const LAST_RESTART_OR_START: u8 = 0xD8;
const MARKER_BYTES: u64 = 2;
const MAX_VISITED_IFDS: usize = 32;
// A tiled DNG has a few hundred tiles.
const MAX_PIECES: u32 = 1 << 16;
// TIFF 6.0 §8 and §15, and Exif 2.3 §4.6.5: where a picture's bytes are and how many.
const DATA_TAGS: [(u16, u16); 3] = [
    (tag::STRIP_OFFSETS, tag::STRIP_BYTE_COUNTS),
    (tag::TILE_OFFSETS, tag::TILE_BYTE_COUNTS),
    (tag::JPEG_OFFSET, tag::JPEG_LENGTH),
];
// Panasonic's strip offset when the raw data is where its own RawDataOffset tag says.
const OFFSET_IS_ELSEWHERE: u32 = u32::MAX;
const PANASONIC_RAW_DATA_OFFSET: u16 = 0x0118;
const ENDS_EARLY: Error = Error::Corrupt("the file ends before its picture does");

/// How long a JPEG or TIFF based file has to be to hold all the pictures it points at.
///
/// A JPEG is followed to the end of its image and of every picture its Multi-Picture Format
/// index lists, a TIFF through its directories to its last strip, tile or embedded JPEG. What
/// comes after, such as a phone's trailer, does not count. Fails when the file ends before it
/// can tell, or is neither.
pub fn data_end(reader: &mut (impl Read + Seek)) -> Result<u64> {
    let mut first_bytes = [0; START_OF_IMAGE.len()];
    reader.seek(SeekFrom::Start(0))?;
    read_whole(reader, &mut first_bytes)?;
    match first_bytes == START_OF_IMAGE {
        true => {
            let image_end = jpeg_image_end(reader)?;
            Ok(image_end.max(end_of_indexed_pictures(reader)?))
        }
        false => tiff_data_end(reader),
    }
}

// Segments are skipped by their length, so a thumbnail's own end of image is never seen.
fn jpeg_image_end(reader: &mut (impl Read + Seek)) -> Result<u64> {
    let mut position = START_OF_IMAGE.len() as u64;
    loop {
        let (marker_position, marker) = find_marker(reader, position)?;
        let after_marker = marker_position + MARKER_BYTES;
        if marker == END_OF_IMAGE {
            return Ok(after_marker);
        }
        let mut segment_length = [0; 2];
        reader.seek(SeekFrom::Start(after_marker))?;
        read_whole(reader, &mut segment_length)?;
        position = after_marker + u64::from(u16::from_be_bytes(segment_length));
    }
}

// The next marker that heads a segment or ends the image, past any entropy-coded data.
fn find_marker(reader: &mut (impl Read + Seek), from: u64) -> Result<(u64, u8)> {
    reader.seek(SeekFrom::Start(from))?;
    let mut chunk = vec![0; SCAN_CHUNK_BYTES];
    let mut chunk_start = from;
    let mut follows_prefix = false;
    loop {
        let read_length = reader.read(&mut chunk)?;
        if read_length == 0 {
            return Err(ENDS_EARLY);
        }
        for (index, &byte) in chunk[..read_length].iter().enumerate() {
            if follows_prefix && heads_a_segment(byte) {
                return Ok((chunk_start + index as u64 - 1, byte));
            }
            follows_prefix = byte == MARKER_PREFIX;
        }
        chunk_start += read_length as u64;
    }
}

fn heads_a_segment(marker: u8) -> bool {
    !matches!(
        marker,
        STUFFED_ZERO | TEMPORARY | FIRST_RESTART..=LAST_RESTART_OR_START | MARKER_PREFIX
    )
}

fn read_whole(reader: &mut impl Read, destination: &mut [u8]) -> Result<()> {
    reader
        .read_exact(destination)
        .map_err(|failure| match failure.kind() {
            io::ErrorKind::UnexpectedEof => ENDS_EARLY,
            _ => Error::Io(failure),
        })
}

fn end_of_indexed_pictures(reader: &mut (impl Read + Seek)) -> Result<u64> {
    let mut source = PagedSource::new(reader)?;
    let length = source.byte_length();
    // An index too damaged to read says nothing about what should follow the image.
    let Some(Some(index)) = none_if_damaged(open_mpf_in_jpeg(&mut source, 0, length))? else {
        return Ok(0);
    };
    let entries = none_if_damaged(read_mp_entries(&mut source, &index))?.unwrap_or_default();
    let ends = entries
        .iter()
        // Offset zero is the primary image, whose end is already known.
        .filter(|entry| entry.offset_from_mpf_header != 0)
        .map(|entry| {
            index.tiff.base + u64::from(entry.offset_from_mpf_header) + u64::from(entry.byte_length)
        });
    Ok(ends.max().unwrap_or(0))
}

fn tiff_data_end(reader: &mut (impl Read + Seek)) -> Result<u64> {
    let mut source = PagedSource::new(reader)?;
    let header = Tiff::open(&mut source, 0)?;
    let mut unvisited = vec![header.first_ifd_offset];
    let mut visited = HashSet::new();
    let mut end = 0;
    while let Some(offset) = unvisited.pop() {
        if offset == 0 || visited.len() >= MAX_VISITED_IFDS || !visited.insert(offset) {
            continue;
        }
        let ifd = header.tiff.read_ifd(&mut source, offset)?;
        end = end.max(end_of_data_in(&mut source, header.tiff, &ifd)?);
        unvisited.push(ifd.next_ifd_offset);
        unvisited.extend(values_of(&mut source, header.tiff, &ifd, tag::SUB_IFDS)?);
    }
    Ok(end)
}

fn end_of_data_in(source: &mut impl Source, tiff: Tiff, ifd: &Ifd) -> Result<u64> {
    let mut end = 0;
    let elsewhere = values_of(source, tiff, ifd, PANASONIC_RAW_DATA_OFFSET)?;
    for (offsets_tag, lengths_tag) in DATA_TAGS {
        let offsets = values_of(source, tiff, ifd, offsets_tag)?;
        let lengths = values_of(source, tiff, ifd, lengths_tag)?;
        let ends = offsets
            .iter()
            .zip(&lengths)
            // Panasonic states no bytes where it does not say how long the raw data is.
            .filter(|&(_, &length)| length > 0)
            .filter_map(|(&offset, &length)| {
                let offset = match offset {
                    OFFSET_IS_ELSEWHERE => *elsewhere.first()?,
                    stated => stated,
                };
                Some(tiff.base + u64::from(offset) + u64::from(length))
            });
        end = ends.fold(end, u64::max);
    }
    Ok(end)
}

fn values_of(source: &mut impl Source, tiff: Tiff, ifd: &Ifd, tag: u16) -> Result<Vec<u32>> {
    match ifd.entry(tag) {
        Some(entry) => tiff.read_unsigned_values_up_to(source, entry, MAX_PIECES),
        None => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn end_of(file: &[u8]) -> Option<u64> {
        data_end(&mut Cursor::new(file)).ok()
    }

    fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
        let length = (payload.len() as u16 + 2).to_be_bytes();
        [&[0xFF, marker][..], &length, payload].concat()
    }

    // Two scans, as a progressive JPEG has, with a stuffed zero and a restart marker.
    fn jpeg_with(app_segment: Vec<u8>) -> Vec<u8> {
        let scan = [
            segment(0xDA, &[0; 4]),
            vec![1, 0xFF, 0x00, 2, 0xFF, 0xD0, 3],
        ]
        .concat();
        [
            vec![0xFF, 0xD8],
            app_segment,
            scan.clone(),
            segment(0xC4, &[0; 3]),
            scan,
            vec![0xFF, 0xD9],
        ]
        .concat()
    }

    // CIPA DC-007 §5.2: a TIFF header, then an index IFD whose MP Entry lists both pictures.
    fn picture_index(secondary_offset: u32, secondary_length: u32) -> Vec<u8> {
        let mut index = b"MPF\0II\x2A\0\x08\0\0\0\x01\0".to_vec();
        index.extend([0x02, 0xB0, 7, 0, 32, 0, 0, 0, 26, 0, 0, 0]);
        index.extend([0; 4]);
        index.extend([0; 16]);
        index.extend([0; 4]);
        index.extend(secondary_length.to_le_bytes());
        index.extend(secondary_offset.to_le_bytes());
        index.extend([0; 4]);
        segment(0xE2, &index)
    }

    #[test]
    fn a_jpeg_ends_with_its_own_image_not_with_the_thumbnail_inside_it() {
        let thumbnail = [0xFF, 0xD8, 0xFF, 0xD9];
        let jpeg = jpeg_with(segment(0xE1, &thumbnail));
        let with_trailer = [&jpeg[..], b"trailer"].concat();

        assert_eq!(end_of(&with_trailer), Some(jpeg.len() as u64));
        for cut in 2..jpeg.len() {
            assert_eq!(end_of(&jpeg[..cut]), None, "cut at {cut}");
        }
    }

    #[test]
    fn a_jpeg_has_to_hold_every_picture_its_index_lists() {
        // The index's offsets count from its own TIFF header, ten bytes into the file.
        const INDEX_HEADER: u32 = 10;
        let primary_length = jpeg_with(picture_index(0, 0)).len() as u32;
        let jpeg = jpeg_with(picture_index(primary_length - INDEX_HEADER, 500));

        assert_eq!(end_of(&jpeg), Some(u64::from(primary_length) + 500));
    }

    #[test]
    fn a_tiff_ends_with_the_last_strip_of_any_of_its_directories() {
        let mut file = b"II\x2A\0\x08\0\0\0".to_vec();
        // IFD0 at 8: one SubIFD at 26.
        file.extend([1, 0, 0x4A, 0x01, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
        // The SubIFD: two strips, at 1000 and 2000, of 10 and 20 bytes.
        file.extend([2, 0, 0x11, 0x01, 4, 0, 2, 0, 0, 0, 56, 0, 0, 0]);
        file.extend([0x17, 0x01, 4, 0, 2, 0, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0]);
        for value in [1000_u32, 2000, 10, 20] {
            file.extend(value.to_le_bytes());
        }

        assert_eq!(end_of(&file), Some(2020));
        assert_eq!(end_of(&file[..40]), None);
    }

    #[test]
    fn a_panasonic_strip_starts_where_its_raw_data_offset_says() {
        let mut file = b"II\x55\0\x08\0\0\0\x03\0".to_vec();
        for (tag, value) in [(0x111_u16, u32::MAX), (0x117, 300), (0x118, 2000)] {
            file.extend(tag.to_le_bytes());
            file.extend([4, 0, 1, 0, 0, 0]);
            file.extend(value.to_le_bytes());
        }
        file.extend([0; 4]);

        assert_eq!(end_of(&file), Some(2300));
    }
}
