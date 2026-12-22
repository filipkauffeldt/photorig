use std::ops::Range;

use crate::tiff::{Source, Tiff, TiffHeader};
use crate::{Error, Result};

pub(super) const START_OF_IMAGE: [u8; 2] = [0xFF, 0xD8];
pub(super) const MARKER_PREFIX: u8 = 0xFF;
pub(super) const END_OF_IMAGE: u8 = 0xD9;
const START_OF_SCAN: u8 = 0xDA;
const APP1: u8 = 0xE1;
const APP2: u8 = 0xE2;
const EXIF_SIGNATURE: &[u8; 6] = b"Exif\0\0";
// Adobe XMP Specification Part 3 §1.1.3: the XMP APP1 segment starts with this identifier.
const XMP_SIGNATURE: &[u8; 29] = b"http://ns.adobe.com/xap/1.0/\0";
// CIPA DC-007 §5.2.1: the MP Extensions APP2 segment starts with this identifier, then a TIFF header.
const MPF_SIGNATURE: &[u8; 4] = b"MPF\0";
// ITU-T T.81 Annex B: a segment length counts itself; SOF0–2 carry precision, height, width.
const SEGMENT_HEADER_BYTES: u64 = 4;
const MARKER_BYTES: u64 = 2;
const FIRST_SOF_MARKER: u8 = 0xC0;
const LAST_SOF_MARKER: u8 = 0xC2;
const FRAME_HEADER_BYTES: usize = 5;
const NOT_A_VIEWABLE_JPEG: Error = Error::Corrupt("not a viewable JPEG");

struct Segment {
    start: u64,
    marker: u8,
    length: u64,
}

impl Segment {
    fn payload_start(&self) -> u64 {
        self.start + SEGMENT_HEADER_BYTES
    }

    fn end(&self) -> u64 {
        self.start + MARKER_BYTES + self.length
    }
}

pub(super) fn read_jpeg_frame_size(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<(u32, u32)> {
    let first_segment = first_segment_after_start_of_image(source, jpeg_start)?;
    let jpeg_end = jpeg_start + byte_length;
    let frame = find_segment(source, first_segment, jpeg_end, is_viewable_frame_marker)?
        .ok_or(NOT_A_VIEWABLE_JPEG)?;
    read_frame_header_size(source, &frame)
}

pub(super) fn starts_a_jpeg(source: &mut impl Source) -> Result<bool> {
    let mut first_bytes = [0; START_OF_IMAGE.len()];
    if !source.contains(0, first_bytes.len() as u64) {
        return Ok(false);
    }
    source.read_at(0, &mut first_bytes)?;
    Ok(first_bytes == START_OF_IMAGE)
}

pub(super) fn open_exif_in_jpeg(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<Option<TiffHeader>> {
    open_tiff_after_signature(source, jpeg_start, byte_length, APP1, EXIF_SIGNATURE)
}

pub(super) fn find_xmp_in_jpeg(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<Option<Range<u64>>> {
    find_after_signature(source, jpeg_start, byte_length, APP1, XMP_SIGNATURE)
}

pub(super) fn open_mpf_in_jpeg(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<Option<TiffHeader>> {
    open_tiff_after_signature(source, jpeg_start, byte_length, APP2, MPF_SIGNATURE)
}

fn open_tiff_after_signature<const SIGNATURE_BYTES: usize>(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
    app_marker: u8,
    signature: &[u8; SIGNATURE_BYTES],
) -> Result<Option<TiffHeader>> {
    match find_after_signature(source, jpeg_start, byte_length, app_marker, signature)? {
        Some(payload) => Tiff::open(source, payload.start).map(Some),
        None => Ok(None),
    }
}

fn find_after_signature<const SIGNATURE_BYTES: usize>(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
    app_marker: u8,
    signature: &[u8; SIGNATURE_BYTES],
) -> Result<Option<Range<u64>>> {
    let mut search_start = first_segment_after_start_of_image(source, jpeg_start)?;
    let jpeg_end = jpeg_start + byte_length;
    while let Some(segment) = find_segment(source, search_start, jpeg_end, |marker| {
        marker == app_marker
    })? {
        if starts_with_signature(source, &segment, signature)? {
            let payload_start = segment.payload_start() + SIGNATURE_BYTES as u64;
            return Ok(Some(payload_start..segment.end()));
        }
        search_start = segment.end();
    }
    Ok(None)
}

fn starts_with_signature<const SIGNATURE_BYTES: usize>(
    source: &mut impl Source,
    segment: &Segment,
    signature: &[u8; SIGNATURE_BYTES],
) -> Result<bool> {
    if segment.end().saturating_sub(segment.payload_start()) < SIGNATURE_BYTES as u64 {
        return Ok(false);
    }
    let mut found = [0; SIGNATURE_BYTES];
    source.read_at(segment.payload_start(), &mut found)?;
    Ok(&found == signature)
}

fn find_segment(
    source: &mut impl Source,
    first_segment_start: u64,
    jpeg_end: u64,
    is_wanted: impl Fn(u8) -> bool,
) -> Result<Option<Segment>> {
    let mut segment_start = first_segment_start;
    while segment_start + SEGMENT_HEADER_BYTES <= jpeg_end {
        let mut segment_header = [0; SEGMENT_HEADER_BYTES as usize];
        source.read_at(segment_start, &mut segment_header)?;
        let [prefix, marker, length_high, length_low] = segment_header;
        if prefix != MARKER_PREFIX {
            return Err(NOT_A_VIEWABLE_JPEG);
        }
        let segment = Segment {
            start: segment_start,
            marker,
            length: u64::from(u16::from_be_bytes([length_high, length_low])),
        };
        match segment.marker {
            MARKER_PREFIX => segment_start += 1,
            marker if is_wanted(marker) => return Ok(Some(segment)),
            START_OF_SCAN | END_OF_IMAGE => return Ok(None),
            _ => segment_start = segment.end(),
        }
    }
    Ok(None)
}

fn first_segment_after_start_of_image(source: &mut impl Source, jpeg_start: u64) -> Result<u64> {
    let mut first_bytes = [0; START_OF_IMAGE.len()];
    source.read_at(jpeg_start, &mut first_bytes)?;
    if first_bytes != START_OF_IMAGE {
        return Err(NOT_A_VIEWABLE_JPEG);
    }
    Ok(jpeg_start + START_OF_IMAGE.len() as u64)
}

fn is_viewable_frame_marker(marker: u8) -> bool {
    (FIRST_SOF_MARKER..=LAST_SOF_MARKER).contains(&marker)
}

fn read_frame_header_size(source: &mut impl Source, frame: &Segment) -> Result<(u32, u32)> {
    let mut frame_header = [0; FRAME_HEADER_BYTES];
    source.read_at(frame.payload_start(), &mut frame_header)?;
    let [_precision, height_high, height_low, width_high, width_low] = frame_header;
    let width = u32::from(u16::from_be_bytes([width_high, width_low]));
    let height = u32::from(u16::from_be_bytes([height_high, height_low]));
    if width == 0 || height == 0 {
        return Err(NOT_A_VIEWABLE_JPEG);
    }
    Ok((width, height))
}
