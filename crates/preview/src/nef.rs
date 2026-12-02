use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use cull_core::{CameraInfo, ImageRecord, Orientation, Rating};

use crate::decode::resize_to_optional_edge;
use crate::tiff::{Ifd, PagedSource, SliceSource, Source, Tiff, none_if_damaged};
use crate::{Error, Result, RgbaImage, decode_jpeg, orient};

use in_camera_rating::read_in_camera_rating;

mod in_camera_rating;

const MAX_VISITED_IFDS: usize = 32;
const MAX_PREALLOCATED_PREVIEW_LENGTH: u64 = 32 << 20;

const START_OF_IMAGE: [u8; 2] = [0xFF, 0xD8];
const MARKER_PREFIX: u8 = 0xFF;
const END_OF_IMAGE: u8 = 0xD9;
const START_OF_SCAN: u8 = 0xDA;
const NOT_A_VIEWABLE_JPEG: Error = Error::Corrupt("not a viewable JPEG");

const NIKON_MAKER_NOTE_SIGNATURE: &[u8; 6] = b"Nikon\0";
const NIKON_TIFF_HEADER_POSITION: u64 = 10;

mod tag {
    pub(super) const IMAGE_WIDTH: u16 = 0x0100;
    pub(super) const IMAGE_HEIGHT: u16 = 0x0101;
    pub(super) const BITS_PER_SAMPLE: u16 = 0x0102;
    pub(super) const COMPRESSION: u16 = 0x0103;
    pub(super) const PHOTOMETRIC: u16 = 0x0106;
    pub(super) const MODEL: u16 = 0x0110;
    pub(super) const STRIP_OFFSETS: u16 = 0x0111;
    pub(super) const ORIENTATION: u16 = 0x0112;
    pub(super) const SAMPLES_PER_PIXEL: u16 = 0x0115;
    pub(super) const STRIP_BYTE_COUNTS: u16 = 0x0117;
    pub(super) const SUB_IFDS: u16 = 0x014A;
    pub(super) const XMP_PACKET: u16 = 0x02BC;
    pub(super) const JPEG_OFFSET: u16 = 0x0201;
    pub(super) const JPEG_LENGTH: u16 = 0x0202;
    pub(super) const EXIF_IFD: u16 = 0x8769;
    pub(super) const DATE_TIME_ORIGINAL: u16 = 0x9003;
    pub(super) const MAKER_NOTE: u16 = 0x927C;
    pub(super) const SUBSEC_TIME_ORIGINAL: u16 = 0x9291;
    pub(super) const BODY_SERIAL: u16 = 0xA431;
    pub(super) const LENS_MODEL: u16 = 0xA434;
    pub(super) const NIKON_LENS_INFO: u16 = 0x0084;
    pub(super) const NIKON_SERIAL: u16 = 0x001D;
    pub(super) const NIKON_PREVIEW_IFD: u16 = 0x0011;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    ChainedIfdThumbnail,
    SubIfdPreview,
    MakerNotePreview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewFormat {
    Jpeg,
    UncompressedRgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preview {
    pub kind: PreviewKind,
    pub format: PreviewFormat,
    pub file_offset: u64,
    pub byte_length: u64,
    pub width: u32,
    pub height: u32,
}

impl Preview {
    pub fn long_edge(&self) -> u32 {
        self.width.max(self.height)
    }

    pub fn slice<'a>(&self, file_bytes: &'a [u8]) -> Result<&'a [u8]> {
        self.byte_range()
            .and_then(|byte_range| file_bytes.get(byte_range))
            .ok_or(Error::Corrupt("preview lies outside the file"))
    }

    pub fn read(&self, reader: &mut (impl Read + Seek)) -> Result<Vec<u8>> {
        reader.seek(SeekFrom::Start(self.file_offset))?;
        let preview_bytes = read_at_most(reader, self.byte_length)?;
        if preview_bytes.len() as u64 != self.byte_length {
            return Err(Error::Corrupt("preview is truncated"));
        }
        Ok(preview_bytes)
    }

    pub fn decode(&self, preview_bytes: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
        match self.format {
            PreviewFormat::Jpeg => decode_jpeg(preview_bytes, max_edge),
            PreviewFormat::UncompressedRgb => {
                let full_size_image = self.expand_rgb_to_rgba(preview_bytes)?;
                resize_to_optional_edge(full_size_image, max_edge)
            }
        }
    }

    fn is_jpeg(&self) -> bool {
        self.format == PreviewFormat::Jpeg
    }

    fn byte_range(&self) -> Option<Range<usize>> {
        let start = usize::try_from(self.file_offset).ok()?;
        let end = self.file_offset.checked_add(self.byte_length)?;
        Some(start..usize::try_from(end).ok()?)
    }

    fn expand_rgb_to_rgba(&self, rgb_bytes: &[u8]) -> Result<RgbaImage> {
        let rgb_length = (self.width as usize) * (self.height as usize) * 3;
        let Some(rgb_pixels) = rgb_bytes.get(..rgb_length) else {
            return Err(Error::Corrupt("thumbnail is truncated"));
        };
        let pixels = rgb_pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[red, green, blue]| [red, green, blue, 255])
            .collect();
        Ok(RgbaImage {
            width: self.width,
            height: self.height,
            pixels,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NefInfo {
    pub capture_time: Option<NaiveDateTime>,
    pub camera: CameraInfo,
    pub orientation: Orientation,
    pub lens: Option<String>,
    pub in_camera_rating: Option<Rating>,
    pub previews: Vec<Preview>,
}

impl NefInfo {
    pub fn from_bytes(file_bytes: &[u8]) -> Result<Self> {
        parse_header(&mut SliceSource(file_bytes))
    }

    pub fn from_reader(reader: &mut (impl Read + Seek)) -> Result<Self> {
        parse_header(&mut PagedSource::new(reader)?)
    }

    pub fn preview_for(&self, long_edge: u32) -> Option<&Preview> {
        self.jpeg_previews()
            .find(|preview| preview.long_edge() >= long_edge)
            .or_else(|| self.full_jpeg())
            .or_else(|| self.previews.last())
    }

    pub fn full_jpeg(&self) -> Option<&Preview> {
        self.jpeg_previews().next_back()
    }

    pub fn apply_to(&self, record: &mut ImageRecord) {
        record.capture_time = self.capture_time;
        record.camera = self.camera.clone();
        record.orientation = self.orientation;
        if let Some(rating) = self.in_camera_rating {
            record.rating = rating;
        }
    }

    fn jpeg_previews(&self) -> impl DoubleEndedIterator<Item = &Preview> {
        self.previews.iter().filter(|preview| preview.is_jpeg())
    }
}

#[derive(Debug)]
pub struct NefFile {
    file: File,
    pub info: NefInfo,
}

impl NefFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut file = File::open(path)?;
        let info = NefInfo::from_reader(&mut file)?;
        Ok(Self { file, info })
    }

    pub fn read(&mut self, preview: &Preview) -> Result<Vec<u8>> {
        preview.read(&mut self.file)
    }

    pub fn render(&mut self, long_edge: u32) -> Result<RgbaImage> {
        let file = &mut self.file;
        let stored_image = decode_best_available_preview(&self.info, long_edge, |preview| {
            let preview_bytes = preview.read(file)?;
            preview.decode(&preview_bytes, Some(long_edge))
        })?;
        Ok(orient(stored_image, self.info.orientation))
    }
}

pub fn render_from_bytes(info: &NefInfo, file_bytes: &[u8], long_edge: u32) -> Result<RgbaImage> {
    let stored_image = decode_best_available_preview(info, long_edge, |preview| {
        preview.decode(preview.slice(file_bytes)?, Some(long_edge))
    })?;
    Ok(orient(stored_image, info.orientation))
}

fn decode_best_available_preview(
    info: &NefInfo,
    long_edge: u32,
    mut decode: impl FnMut(&Preview) -> Result<RgbaImage>,
) -> Result<RgbaImage> {
    let preferred = *info.preview_for(long_edge).ok_or(Error::NoPreview)?;
    match decode(&preferred) {
        Ok(decoded_image) => Ok(decoded_image),
        Err(preferred_failure) => info
            .previews
            .iter()
            .rev()
            .filter(|fallback| **fallback != preferred)
            .find_map(|fallback| decode(fallback).ok())
            .ok_or(preferred_failure),
    }
}

fn read_at_most(reader: &mut impl Read, byte_length: u64) -> Result<Vec<u8>> {
    let capacity = byte_length.min(MAX_PREALLOCATED_PREVIEW_LENGTH) as usize;
    let mut read_bytes = Vec::with_capacity(capacity);
    reader.take(byte_length).read_to_end(&mut read_bytes)?;
    Ok(read_bytes)
}

fn parse_header(source: &mut impl Source) -> Result<NefInfo> {
    let (tiff, main_ifd_offset) = Tiff::open(source, 0)?;
    let main_ifd = tiff.read_ifd(source, main_ifd_offset)?;
    let exif_ifd = read_exif_ifd(source, tiff, &main_ifd)?;
    let maker_note = read_nikon_maker_note(source, exif_ifd.as_ref())?;
    let capture_time = read_capture_time(source, tiff, &main_ifd, exif_ifd.as_ref())?;
    let camera = read_camera(
        source,
        tiff,
        &main_ifd,
        exif_ifd.as_ref(),
        maker_note.as_ref(),
    )?;
    let orientation = read_orientation(source, tiff, &main_ifd)?;
    let lens = read_lens(source, tiff, exif_ifd.as_ref(), maker_note.as_ref())?;
    let in_camera_rating = read_in_camera_rating(source, &main_ifd)?;

    let mut previews = read_maker_note_previews(source, maker_note.as_ref())?;
    previews.extend(read_ifd_tree_previews(
        source,
        tiff,
        main_ifd_offset,
        &main_ifd,
    )?);
    sort_smallest_first_without_duplicates(&mut previews);

    Ok(NefInfo {
        capture_time,
        camera,
        orientation,
        lens,
        in_camera_rating,
        previews,
    })
}

fn read_lens(
    source: &mut impl Source,
    tiff: Tiff,
    exif_ifd: Option<&Ifd>,
    maker_note: Option<&MakerNote>,
) -> Result<Option<String>> {
    let exif_lens_model = match exif_ifd {
        Some(exif_ifd) => tiff.read_text(source, exif_ifd, tag::LENS_MODEL)?,
        None => None,
    };
    if exif_lens_model.is_some() {
        return Ok(exif_lens_model);
    }
    let Some(MakerNote { tiff, ifd }) = maker_note else {
        return Ok(None);
    };
    let lens_info = tiff.read_rationals(source, ifd, tag::NIKON_LENS_INFO)?;
    Ok(lens_info.and_then(|values| describe_lens_info(&values)))
}

fn describe_lens_info(values: &[f64]) -> Option<String> {
    let &[
        shortest_focal,
        longest_focal,
        widest_aperture,
        narrowest_aperture,
    ] = values
    else {
        return None;
    };
    let plausible = [
        shortest_focal,
        longest_focal,
        widest_aperture,
        narrowest_aperture,
    ]
    .iter()
    .all(|value| value.is_finite() && *value > 0.0);
    if !plausible {
        return None;
    }
    let focal = match shortest_focal == longest_focal {
        true => format!("{}mm", compact_number(shortest_focal)),
        false => format!(
            "{}-{}mm",
            compact_number(shortest_focal),
            compact_number(longest_focal)
        ),
    };
    let aperture = match widest_aperture == narrowest_aperture {
        true => format!("f/{}", compact_number(widest_aperture)),
        false => format!(
            "f/{}-{}",
            compact_number(widest_aperture),
            compact_number(narrowest_aperture)
        ),
    };
    Some(format!("{focal} {aperture}"))
}

fn compact_number(value: f64) -> String {
    let one_decimal = format!("{value:.1}");
    one_decimal
        .strip_suffix(".0")
        .map_or(one_decimal.clone(), str::to_owned)
}

fn read_exif_ifd(source: &mut impl Source, tiff: Tiff, main_ifd: &Ifd) -> Result<Option<Ifd>> {
    let Some(exif_offset) = tiff.first_unsigned_value(source, main_ifd, tag::EXIF_IFD)? else {
        return Ok(None);
    };
    none_if_damaged(tiff.read_ifd(source, exif_offset))
}

struct MakerNote {
    tiff: Tiff,
    ifd: Ifd,
}

fn read_nikon_maker_note(
    source: &mut impl Source,
    exif_ifd: Option<&Ifd>,
) -> Result<Option<MakerNote>> {
    let Some(entry) = exif_ifd.and_then(|exif_ifd| exif_ifd.entry(tag::MAKER_NOTE)) else {
        return Ok(None);
    };
    let parsed = none_if_damaged(parse_nikon_maker_note(source, entry.value_position))?;
    Ok(parsed.flatten())
}

fn parse_nikon_maker_note(
    source: &mut impl Source,
    maker_note_start: u64,
) -> Result<Option<MakerNote>> {
    let mut signature = [0; 6];
    source.read_at(maker_note_start, &mut signature)?;
    if &signature != NIKON_MAKER_NOTE_SIGNATURE {
        return Ok(None);
    }
    // The MakerNote embeds its own TIFF header, with its own byte order and offset base.
    let (tiff, ifd_offset) = Tiff::open(source, maker_note_start + NIKON_TIFF_HEADER_POSITION)?;
    let ifd = tiff.read_ifd(source, ifd_offset)?;
    Ok(Some(MakerNote { tiff, ifd }))
}

fn read_capture_time(
    source: &mut impl Source,
    tiff: Tiff,
    main_ifd: &Ifd,
    exif_ifd: Option<&Ifd>,
) -> Result<Option<NaiveDateTime>> {
    let exif_capture_time = match exif_ifd {
        Some(exif_ifd) => read_exif_capture_time(source, tiff, exif_ifd)?,
        None => None,
    };
    match exif_capture_time {
        Some(capture_time) => Ok(Some(capture_time)),
        None => {
            let date_time = tiff.read_text(source, main_ifd, tag::DATE_TIME_ORIGINAL)?;
            Ok(date_time.and_then(|date_time| parse_capture_time(&date_time, None)))
        }
    }
}

fn read_exif_capture_time(
    source: &mut impl Source,
    tiff: Tiff,
    exif_ifd: &Ifd,
) -> Result<Option<NaiveDateTime>> {
    let subseconds = tiff.read_text(source, exif_ifd, tag::SUBSEC_TIME_ORIGINAL)?;
    let date_time = tiff.read_text(source, exif_ifd, tag::DATE_TIME_ORIGINAL)?;
    Ok(date_time.and_then(|date_time| parse_capture_time(&date_time, subseconds.as_deref())))
}

fn read_camera(
    source: &mut impl Source,
    tiff: Tiff,
    main_ifd: &Ifd,
    exif_ifd: Option<&Ifd>,
    maker_note: Option<&MakerNote>,
) -> Result<CameraInfo> {
    let model = tiff.read_text(source, main_ifd, tag::MODEL)?;
    let exif_serial = match exif_ifd {
        Some(exif_ifd) => tiff.read_text(source, exif_ifd, tag::BODY_SERIAL)?,
        None => None,
    };
    let serial = match (exif_serial, maker_note) {
        (Some(serial), _) => Some(serial),
        (None, Some(note)) => note.tiff.read_text(source, &note.ifd, tag::NIKON_SERIAL)?,
        (None, None) => None,
    };
    Ok(CameraInfo { model, serial })
}

fn read_orientation(source: &mut impl Source, tiff: Tiff, main_ifd: &Ifd) -> Result<Orientation> {
    let exif_value = tiff.first_unsigned_value(source, main_ifd, tag::ORIENTATION)?;
    Ok(exif_value.map_or_else(Orientation::default, |value| {
        Orientation::from_exif(u16::try_from(value).unwrap_or(1))
    }))
}

fn read_maker_note_previews(
    source: &mut impl Source,
    maker_note: Option<&MakerNote>,
) -> Result<Vec<Preview>> {
    let Some(MakerNote { tiff, ifd }) = maker_note else {
        return Ok(Vec::new());
    };
    let Some(preview_ifd_offset) =
        tiff.first_unsigned_value(source, ifd, tag::NIKON_PREVIEW_IFD)?
    else {
        return Ok(Vec::new());
    };
    match none_if_damaged(tiff.read_ifd(source, preview_ifd_offset))? {
        Some(preview_ifd) => {
            read_previews_in_ifd(source, *tiff, &preview_ifd, PreviewKind::MakerNotePreview)
        }
        None => Ok(Vec::new()),
    }
}

fn read_ifd_tree_previews(
    source: &mut impl Source,
    tiff: Tiff,
    main_ifd_offset: u32,
    main_ifd: &Ifd,
) -> Result<Vec<Preview>> {
    let main_kind = PreviewKind::ChainedIfdThumbnail;
    let mut unvisited = linked_ifds(source, tiff, main_ifd, main_kind)?;
    let mut previews = read_previews_in_ifd(source, tiff, main_ifd, main_kind)?;
    let mut visited = HashSet::from([main_ifd_offset]);
    while let Some((ifd_offset, kind)) = unvisited.pop() {
        if visited.len() >= MAX_VISITED_IFDS || !visited.insert(ifd_offset) {
            continue;
        }
        let Some(ifd) = none_if_damaged(tiff.read_ifd(source, ifd_offset))? else {
            continue;
        };
        unvisited.extend(linked_ifds(source, tiff, &ifd, kind)?);
        previews.extend(read_previews_in_ifd(source, tiff, &ifd, kind)?);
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

fn sort_smallest_first_without_duplicates(previews: &mut Vec<Preview>) {
    previews.sort_by_key(|preview| (preview.long_edge(), preview.byte_length));
    previews.dedup_by_key(|preview| preview.file_offset);
}

fn read_previews_in_ifd(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
) -> Result<Vec<Preview>> {
    let jpeg_preview = read_jpeg_preview(source, tiff, ifd, kind)?;
    let rgb_preview = read_uncompressed_rgb_preview(source, tiff, ifd, kind)?;
    Ok([jpeg_preview, rgb_preview].into_iter().flatten().collect())
}

fn read_jpeg_preview(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
) -> Result<Option<Preview>> {
    let relative_offset = tiff.first_unsigned_value(source, ifd, tag::JPEG_OFFSET)?;
    let stored_length = tiff.first_unsigned_value(source, ifd, tag::JPEG_LENGTH)?;
    let (Some(relative_offset), Some(stored_length)) = (relative_offset, stored_length) else {
        return Ok(None);
    };
    let file_offset = tiff.base + u64::from(relative_offset);
    let byte_length = u64::from(stored_length);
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
    let is_stored_in_several_strips = ifd
        .entry(tag::STRIP_OFFSETS)
        .is_some_and(|entry| entry.byte_length() > 4);
    let required_values = [
        (tag::COMPRESSION, 1),
        (tag::PHOTOMETRIC, 2),
        (tag::SAMPLES_PER_PIXEL, 3),
        (tag::BITS_PER_SAMPLE, 8),
    ];
    for (required_tag, required_value) in required_values {
        if tiff.first_unsigned_value(source, ifd, required_tag)? != Some(required_value) {
            return Ok(false);
        }
    }
    Ok(!is_stored_in_several_strips)
}

fn holds_all_its_pixels(source: &impl Source, preview: &Preview) -> bool {
    let pixel_bytes = u64::from(preview.width) * u64::from(preview.height) * 3;
    pixel_bytes > 0
        && pixel_bytes <= preview.byte_length
        && source.contains(preview.file_offset, preview.byte_length)
}

fn read_jpeg_frame_size(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<(u32, u32)> {
    let jpeg_end = jpeg_start + byte_length;
    require_start_of_image(source, jpeg_start)?;
    let mut segment_start = jpeg_start + 2;
    while segment_start + 4 <= jpeg_end {
        let mut segment_header = [0; 4];
        source.read_at(segment_start, &mut segment_header)?;
        let [prefix, marker, length_high, length_low] = segment_header;
        if prefix != MARKER_PREFIX {
            return Err(NOT_A_VIEWABLE_JPEG);
        }
        match marker {
            MARKER_PREFIX => segment_start += 1,
            marker if is_viewable_frame_marker(marker) => {
                return read_frame_header_size(source, segment_start);
            }
            START_OF_SCAN | END_OF_IMAGE => return Err(NOT_A_VIEWABLE_JPEG),
            _ => segment_start += 2 + u64::from(u16::from_be_bytes([length_high, length_low])),
        }
    }
    Err(NOT_A_VIEWABLE_JPEG)
}

fn require_start_of_image(source: &mut impl Source, jpeg_start: u64) -> Result<()> {
    let mut first_bytes = [0; 2];
    source.read_at(jpeg_start, &mut first_bytes)?;
    if first_bytes != START_OF_IMAGE {
        return Err(NOT_A_VIEWABLE_JPEG);
    }
    Ok(())
}

fn is_viewable_frame_marker(marker: u8) -> bool {
    // Baseline, extended and progressive only: lossless JPEG in a RAW file is sensor data.
    matches!(marker, 0xC0..=0xC2)
}

fn read_frame_header_size(source: &mut impl Source, segment_start: u64) -> Result<(u32, u32)> {
    let mut frame_header = [0; 5];
    source.read_at(segment_start + 4, &mut frame_header)?;
    let [_precision, height_high, height_low, width_high, width_low] = frame_header;
    let width = u32::from(u16::from_be_bytes([width_high, width_low]));
    let height = u32::from(u16::from_be_bytes([height_high, height_low]));
    if width == 0 || height == 0 {
        return Err(NOT_A_VIEWABLE_JPEG);
    }
    Ok((width, height))
}

fn parse_capture_time(date_time: &str, subseconds: Option<&str>) -> Option<NaiveDateTime> {
    let [year, month, day, hour, minute, second] = parse_date_time_fields(date_time)?;
    let nanoseconds = parse_subseconds_as_nanoseconds(subseconds.unwrap_or(""))?;
    let date = NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)?;
    let time = NaiveTime::from_hms_nano_opt(hour, minute, second, nanoseconds)?;
    Some(date.and_time(time))
}

fn parse_date_time_fields(date_time: &str) -> Option<[u32; 6]> {
    let mut fields = date_time
        .split([':', ' '])
        .map(|field| field.trim().parse::<u32>().ok());
    let mut next_field = || fields.next().flatten();
    Some([
        next_field()?,
        next_field()?,
        next_field()?,
        next_field()?,
        next_field()?,
        next_field()?,
    ])
}

fn parse_subseconds_as_nanoseconds(subseconds: &str) -> Option<u32> {
    let fraction_digits: String = subseconds
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .take(9)
        .collect();
    format!("{fraction_digits:0<9}").parse().ok()
}

#[cfg(test)]
mod tests;
