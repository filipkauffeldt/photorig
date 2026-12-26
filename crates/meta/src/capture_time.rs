use std::fs;
use std::path::{Path, PathBuf};

use chrono::{NaiveDateTime, Timelike};
use photorig_core::Rating;

use crate::atomic_replace::{replace_file_with, replace_file_with_bytes};
use crate::change::MetadataChange;
use crate::error::Result;
use crate::jpeg::{
    self, APP1_MARKER, EOI_MARKER, JpegMetadataEmbed, MARKER_PREFIX, SEGMENT_LENGTH_FIELD_BYTES,
    SOS_MARKER,
};
use crate::paths::{
    MetadataTarget, existing_sidecar_of, is_dng_path, is_jpeg_path, metadata_target,
    sidecar_path_for,
};
use crate::photo::{read_photo_metadata, write_metadata_change};
use crate::tiff::read_dng_blocks;
use crate::tiff_metadata::{dng_capture_dates, write_dng_capture_dates};
use crate::xml::XmlElement;
use crate::xmp::{
    EXIF_NAMESPACE, PHOTOSHOP_NAMESPACE, XMP_NAMESPACE, carries_no_properties, has_property,
    merge_metadata, new_document, parse_xmp, remove_simple_date, serialize_packet, set_simple_date,
    simple, simple_date_text,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoredCaptureDates {
    pub exif_date_time_original: Option<String>,
    pub xmp_create_date: Option<String>,
    pub photoshop_date_created: Option<String>,
}

impl StoredCaptureDates {
    pub fn at(time: NaiveDateTime) -> Self {
        let with_fraction = xmp_date_with_fraction(time);
        Self {
            exif_date_time_original: Some(with_fraction.clone()),
            xmp_create_date: Some(with_fraction),
            photoshop_date_created: Some(xmp_date(time)),
        }
    }

    pub(crate) fn read_from(document: &XmlElement) -> Self {
        Self {
            exif_date_time_original: simple_date_text(document, EXIF_NAMESPACE, "DateTimeOriginal"),
            xmp_create_date: simple_date_text(document, XMP_NAMESPACE, "CreateDate"),
            photoshop_date_created: simple_date_text(document, PHOTOSHOP_NAMESPACE, "DateCreated"),
        }
    }

    pub(crate) fn write_to(&self, document: &mut XmlElement) {
        write_date(
            document,
            (EXIF_NAMESPACE, "exif", "DateTimeOriginal"),
            &self.exif_date_time_original,
        );
        write_date(
            document,
            (XMP_NAMESPACE, "xmp", "CreateDate"),
            &self.xmp_create_date,
        );
        write_date(
            document,
            (PHOTOSHOP_NAMESPACE, "photoshop", "DateCreated"),
            &self.photoshop_date_created,
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureTimeShift {
    pub before: NaiveDateTime,
    pub after: NaiveDateTime,
    pub previous_dates: StoredCaptureDates,
    sidecar_before: Option<String>,
    sidecar_after: Option<String>,
    new_sidecar_rating: Option<Rating>,
}

impl CaptureTimeShift {
    /// Rates a sidecar this shift created, so that undoing the shift still removes it and
    /// redoing the shift rates it again.
    pub fn rate_the_new_sidecar(&mut self, path: &Path, rating: Rating) -> Result<()> {
        // A DNG is given no sidecar, and what a camera rated it is inside it already.
        if self.sidecar_before.is_none() && !is_dng_path(path) {
            write_metadata_change(path, &MetadataChange::of_rating(rating))?;
            self.sidecar_after = read_sidecar_text(path);
            self.new_sidecar_rating = Some(rating);
        }
        Ok(())
    }
}

const EXIF_APP1_SIGNATURE: &[u8] = b"Exif\0\0";
const ASCII_TYPE: u16 = 2;
// CIPA DC-008: Exif date tags 0x9003/0x9004/0x8769 and 20-byte "YYYY:MM:DD HH:MM:SS\0" value.
const EXIF_DATE_LENGTH: u32 = 20;
const DATE_TIME_ORIGINAL_TAG: u16 = 0x9003;
const DATE_TIME_DIGITIZED_TAG: u16 = 0x9004;
const EXIF_IFD_TAG: u16 = 0x8769;
// TIFF 6.0 §2: header fields, IFD count, 12-byte entries (tag, type, count, value).
const FIRST_IFD_OFFSET_POSITION: usize = 4;
const ENTRY_COUNT_BYTES: usize = 2;
const ENTRY_BYTES: usize = 12;
const ENTRY_TYPE_OFFSET: usize = 2;
const ENTRY_COUNT_OFFSET: usize = 4;
const ENTRY_VALUE_OFFSET: usize = 8;
const SOI_BYTES: usize = 2;
const MARKER_BYTES: usize = 2;

/// The capture time XMP states, which [`stated_or_camera_time`] puts beside the camera's own.
pub fn xmp_capture_time(path: &Path) -> Option<NaiveDateTime> {
    let date = match read_sidecar_stating_a_capture_date(path) {
        Some(sidecar) => first_capture_date(&sidecar),
        None => first_capture_date(&read_dng_blocks(path).ok()?.xmp_document()?),
    };
    date?.parse::<NaiveDateTime>().ok()
}

/// The stated time stands over the camera's, unless it is only the camera's without its fraction
/// of a second, as programs that write whole seconds leave it.
pub fn stated_or_camera_time(
    stated: Option<NaiveDateTime>,
    camera: Option<NaiveDateTime>,
) -> Option<NaiveDateTime> {
    match camera {
        Some(camera) if stated == camera.with_nanosecond(0) => Some(camera),
        _ => stated.or(camera),
    }
}

fn read_sidecar_stating_a_capture_date(path: &Path) -> Option<XmlElement> {
    let packet = fs::read_to_string(existing_sidecar_of(path)?).ok()?;
    parse_xmp(&packet).ok().filter(states_a_capture_date)
}

pub fn shift_capture_time(
    path: &Path,
    current: NaiveDateTime,
    offset_seconds: i64,
) -> Result<Option<CaptureTimeShift>> {
    let Some(after) = current
        .checked_add_signed(chrono::TimeDelta::seconds(offset_seconds))
        .filter(|&after| after != current)
    else {
        return Ok(None);
    };
    let previous_dates = read_previous_dates(path)?;
    let sidecar_before = read_sidecar_text(path);
    write_capture_time(path, after, &StoredCaptureDates::at(after))?;
    let sidecar_after = read_sidecar_text(path);
    Ok(Some(CaptureTimeShift {
        before: current,
        after,
        previous_dates,
        sidecar_before,
        sidecar_after,
        new_sidecar_rating: None,
    }))
}

pub fn undo_capture_time_shift(path: &Path, shift: &CaptureTimeShift) -> Result<()> {
    if is_dng_path(path) {
        write_capture_time(path, shift.before, &shift.previous_dates)?;
        return put_back_the_sidecar_dates(path, shift.sidecar_before.as_deref());
    }
    if sidecar_is_as_the_shift_left_it(path, shift) {
        return restore_sidecar_as_it_was(path, shift);
    }
    write_capture_time(path, shift.before, &shift.previous_dates)?;
    if shift.sidecar_before.is_none() {
        remove_the_sidecar_if_blank(path)?;
    }
    Ok(())
}

pub fn redo_capture_time_shift(path: &Path, shift: &CaptureTimeShift) -> Result<()> {
    let creates_the_sidecar = read_sidecar_text(path).is_none();
    write_capture_time(path, shift.after, &StoredCaptureDates::at(shift.after))?;
    match shift.new_sidecar_rating {
        Some(rating) if creates_the_sidecar => {
            write_metadata_change(path, &MetadataChange::of_rating(rating))
        }
        _ => Ok(()),
    }
}

fn read_previous_dates(path: &Path) -> Result<StoredCaptureDates> {
    match (is_jpeg_path(path), is_dng_path(path)) {
        (true, _) => read_embedded_dates(path),
        (_, true) => dng_capture_dates(path),
        _ => read_sidecar_dates(&sidecar_of(path)),
    }
}

fn read_sidecar_dates(sidecar: &Path) -> Result<StoredCaptureDates> {
    match sidecar.exists() {
        true => {
            let document = parse_xmp(&fs::read_to_string(sidecar)?)?;
            Ok(StoredCaptureDates::read_from(&document))
        }
        false => Ok(StoredCaptureDates::default()),
    }
}

fn read_sidecar_text(path: &Path) -> Option<String> {
    match is_jpeg_path(path) {
        true => None,
        false => fs::read_to_string(sidecar_of(path)).ok(),
    }
}

fn sidecar_is_as_the_shift_left_it(path: &Path, shift: &CaptureTimeShift) -> bool {
    shift.sidecar_after.is_some() && read_sidecar_text(path) == shift.sidecar_after
}

fn restore_sidecar_as_it_was(path: &Path, shift: &CaptureTimeShift) -> Result<()> {
    let sidecar = sidecar_of(path);
    match &shift.sidecar_before {
        Some(text) => replace_file_with_bytes(&sidecar, text.as_bytes()),
        None => Ok(fs::remove_file(&sidecar)?),
    }
}

fn read_embedded_dates(path: &Path) -> Result<StoredCaptureDates> {
    let segments = jpeg::read_jpeg_segments(fs::File::open(path)?)?;
    let document = match segments.xmp_packet() {
        Some(packet) => parse_xmp(&String::from_utf8_lossy(packet))?,
        None => new_document(),
    };
    Ok(StoredCaptureDates::read_from(&document))
}

fn write_capture_time(
    path: &Path,
    clock_time: NaiveDateTime,
    dates: &StoredCaptureDates,
) -> Result<()> {
    match (is_jpeg_path(path), is_dng_path(path)) {
        (true, _) => write_dates_in_jpeg(path, clock_time, dates),
        (_, true) => write_dates_in_dng(path, dates),
        _ => write_dates_in_sidecar(path, dates),
    }
}

fn sidecar_of(path: &Path) -> PathBuf {
    match metadata_target(path) {
        MetadataTarget::Sidecar(sidecar) => sidecar,
        MetadataTarget::Embedded => sidecar_path_for(path),
    }
}

fn write_dates_in_sidecar(path: &Path, dates: &StoredCaptureDates) -> Result<()> {
    let sidecar = sidecar_of(path);
    let mut document = match sidecar.exists() {
        true => parse_xmp(&fs::read_to_string(&sidecar)?)?,
        false => new_document(),
    };
    dates.write_to(&mut document);
    replace_file_with_bytes(&sidecar, serialize_packet(&document).as_bytes())
}

fn write_dates_in_dng(path: &Path, dates: &StoredCaptureDates) -> Result<()> {
    let modified = fs::metadata(path)?.modified()?;
    write_dng_capture_dates(path, &sidecar_of(path), dates)?;
    restore_modified_time(path, modified);
    Ok(())
}

// The shift took these from a sidecar beside the DNG, which would otherwise stay without them.
fn put_back_the_sidecar_dates(path: &Path, sidecar_before: Option<&str>) -> Result<()> {
    let sidecar = sidecar_of(path);
    let Some(sidecar_before) = sidecar_before.filter(|_| sidecar.exists()) else {
        return Ok(());
    };
    let held = parse_xmp(&fs::read_to_string(&sidecar)?)?;
    let mut document = held.clone();
    StoredCaptureDates::read_from(&parse_xmp(sidecar_before)?).write_to(&mut document);
    if document != held {
        replace_file_with_bytes(&sidecar, serialize_packet(&document).as_bytes())?;
    }
    Ok(())
}

fn remove_the_sidecar_if_blank(path: &Path) -> Result<()> {
    let sidecar = sidecar_of(path);
    let Ok(packet) = fs::read_to_string(&sidecar) else {
        return Ok(());
    };
    if carries_no_properties(&parse_xmp(&packet)?) {
        fs::remove_file(&sidecar)?;
    }
    Ok(())
}

fn write_dates_in_jpeg(
    path: &Path,
    clock_time: NaiveDateTime,
    dates: &StoredCaptureDates,
) -> Result<()> {
    let mut metadata = read_photo_metadata(path)?;
    metadata.fields.date_created = dates.photoshop_date_created.clone();
    let mut bytes = fs::read(path)?;
    patch_exif_capture_times(&mut bytes, clock_time);
    let segments = jpeg::read_jpeg_segments(&mut &bytes[..])?;
    let mut document = match segments.xmp_packet() {
        Some(packet) => parse_xmp(&String::from_utf8_lossy(packet))?,
        None => new_document(),
    };
    merge_metadata(&mut document, &metadata);
    dates.write_to(&mut document);
    let embed = JpegMetadataEmbed {
        xmp_packet: serialize_packet(&document).into_bytes(),
        iim_block: crate::iim::encode_iim_merged(&metadata.fields, &concatenated_iim(&segments)?)?,
    };
    let modified = fs::File::open(path)?.metadata()?.modified()?;
    replace_file_with(path, |part_file| {
        jpeg::embed_metadata(&mut &bytes[..], part_file, &embed)?;
        Ok(())
    })?;
    restore_modified_time(path, modified);
    Ok(())
}

fn concatenated_iim(segments: &jpeg::JpegSegments) -> Result<Vec<u8>> {
    let mut blocks = Vec::new();
    for resource in crate::iim::iptc_resources(&segments.photoshop_resources()?) {
        blocks.extend(resource.iter().copied());
    }
    Ok(blocks)
}

fn write_date(
    document: &mut XmlElement,
    (namespace, prefix, local): (&'static str, &'static str, &'static str),
    date: &Option<String>,
) {
    match date {
        Some(date) => set_simple_date(document, namespace, prefix, local, date),
        None => remove_simple_date(document, namespace, prefix, local),
    }
}

const CAPTURE_DATE_PROPERTIES: [(&str, &str); 3] = [
    (EXIF_NAMESPACE, "DateTimeOriginal"),
    (PHOTOSHOP_NAMESPACE, "DateCreated"),
    (XMP_NAMESPACE, "CreateDate"),
];

pub(crate) fn states_a_capture_date(document: &XmlElement) -> bool {
    CAPTURE_DATE_PROPERTIES
        .iter()
        .any(|&(namespace, local)| has_property(document, simple(namespace, "", local)))
}

fn first_capture_date(document: &XmlElement) -> Option<String> {
    CAPTURE_DATE_PROPERTIES
        .iter()
        .find_map(|&(namespace, local)| simple_date_text(document, namespace, local))
}

fn xmp_date(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn xmp_date_with_fraction(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%dT%H:%M:%S%.f").to_string()
}

fn exif_date(time: NaiveDateTime) -> String {
    format!("{}\0", time.format("%Y:%m:%d %H:%M:%S"))
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Endian {
    Little,
    Big,
}

impl Endian {
    pub(crate) fn of(block: &[u8]) -> Option<Self> {
        match block.get(0..2)? {
            b"II" => Some(Self::Little),
            b"MM" => Some(Self::Big),
            _ => None,
        }
    }

    pub(crate) fn u16_from(self, bytes: [u8; 2]) -> u16 {
        self.u16(&bytes)
    }

    pub(crate) fn u16_bytes(self, value: u16) -> [u8; 2] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }

    pub(crate) fn u32_bytes(self, value: u32) -> [u8; 4] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }

    fn u16(&self, bytes: &[u8]) -> u16 {
        let [first, second] = bytes else {
            return 0;
        };
        match self {
            Self::Little => u16::from_le_bytes([*first, *second]),
            Self::Big => u16::from_be_bytes([*first, *second]),
        }
    }

    fn u32(&self, bytes: &[u8]) -> u32 {
        let [first, second, third, fourth] = bytes else {
            return 0;
        };
        match self {
            Self::Little => u32::from_le_bytes([*first, *second, *third, *fourth]),
            Self::Big => u32::from_be_bytes([*first, *second, *third, *fourth]),
        }
    }
}

fn patch_exif_capture_times(bytes: &mut [u8], after: NaiveDateTime) -> bool {
    let Some(payload) = exif_payload_mut(bytes) else {
        return false;
    };
    let start = EXIF_APP1_SIGNATURE.len();
    let Some(block) = payload.get_mut(start..) else {
        return false;
    };
    let Some(endian) = Endian::of(block) else {
        return false;
    };
    let Some(ifd0) = read_u32(block, endian, FIRST_IFD_OFFSET_POSITION) else {
        return false;
    };
    let Some(exif_ifd) = ifd_offset(block, endian, ifd0 as usize) else {
        return false;
    };
    let value = exif_date(after);
    let mut patched = false;
    for tag in [DATE_TIME_ORIGINAL_TAG, DATE_TIME_DIGITIZED_TAG] {
        patched |= patch_ascii_entry(block, endian, exif_ifd as usize, tag, &value);
    }
    patched
}

fn ifd_offset(block: &[u8], endian: Endian, ifd: usize) -> Option<u32> {
    let entries = read_u16(block, endian, ifd)?;
    for position in 0..entries as usize {
        let entry = ifd + ENTRY_COUNT_BYTES + position * ENTRY_BYTES;
        let tag = read_u16(block, endian, entry)?;
        if tag == EXIF_IFD_TAG {
            return read_u32(block, endian, entry + ENTRY_VALUE_OFFSET);
        }
    }
    None
}

fn patch_ascii_entry(block: &mut [u8], endian: Endian, ifd: usize, tag: u16, value: &str) -> bool {
    let entries = match read_u16(block, endian, ifd) {
        Some(entries) => entries as usize,
        None => return false,
    };
    for position in 0..entries {
        let entry = ifd + ENTRY_COUNT_BYTES + position * ENTRY_BYTES;
        if read_u16(block, endian, entry) != Some(tag) {
            continue;
        }
        let value_type = read_u16(block, endian, entry + ENTRY_TYPE_OFFSET).unwrap_or_default();
        let count = read_u32(block, endian, entry + ENTRY_COUNT_OFFSET).unwrap_or_default();
        if value_type != ASCII_TYPE || count != EXIF_DATE_LENGTH {
            return false;
        }
        let Some(offset) = read_u32(block, endian, entry + ENTRY_VALUE_OFFSET) else {
            return false;
        };
        let offset = offset as usize;
        let written = block
            .get_mut(offset..offset + value.len())
            .map(|destination| {
                destination.copy_from_slice(value.as_bytes());
                true
            })
            .unwrap_or(false);
        return written;
    }
    false
}

pub(crate) fn read_u16(block: &[u8], endian: Endian, at: usize) -> Option<u16> {
    Some(endian.u16(block.get(at..at + 2)?))
}

pub(crate) fn read_u32(block: &[u8], endian: Endian, at: usize) -> Option<u32> {
    Some(endian.u32(block.get(at..at + 4)?))
}

fn exif_payload_mut(bytes: &mut [u8]) -> Option<&mut [u8]> {
    let (start, end) = exif_payload_range(bytes)?;
    bytes.get_mut(start..end)
}

fn exif_payload_range(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut cursor = SOI_BYTES;
    while bytes.get(cursor) == Some(&MARKER_PREFIX) {
        let marker = *bytes.get(cursor + 1)?;
        if marker == SOS_MARKER || marker == EOI_MARKER {
            return None;
        }
        let length_start = cursor + MARKER_BYTES;
        let length_bytes =
            bytes.get(length_start..length_start + usize::from(SEGMENT_LENGTH_FIELD_BYTES))?;
        let length = u16::from_be_bytes([length_bytes[0], length_bytes[1]]) as usize;
        let payload_start = length_start + usize::from(SEGMENT_LENGTH_FIELD_BYTES);
        let payload = payload_start..cursor + MARKER_BYTES + length;
        if marker == APP1_MARKER
            && bytes
                .get(payload.clone())
                .is_some_and(|found| found.starts_with(EXIF_APP1_SIGNATURE))
        {
            return Some((payload.start, payload.end));
        }
        cursor += MARKER_BYTES + length;
    }
    None
}

fn restore_modified_time(path: &Path, modified: std::time::SystemTime) {
    if let Ok(file) = fs::File::options().write(true).open(path) {
        let _ = file.set_times(
            fs::FileTimes::new()
                .set_accessed(modified)
                .set_modified(modified),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmp::read_metadata;

    fn sample_tiff_with_capture_time(endian: Endian) -> Vec<u8> {
        let mut tiff = Vec::new();
        match endian {
            Endian::Little => tiff.extend(b"II*\0"),
            Endian::Big => tiff.extend(b"MM\0*"),
        }
        let ifd0_offset: u32 = 8;
        tiff.extend(ifd0_offset.to_endian_bytes(endian));
        let entries: u16 = 1;
        tiff.extend(entries.to_endian_bytes(endian));
        let exif_ifd_offset: u32 = 26;
        tiff.extend(EXIF_IFD_TAG.to_endian_bytes(endian));
        tiff.extend([0u8, 4u8]);
        tiff.extend(1u32.to_endian_bytes(endian));
        tiff.extend(exif_ifd_offset.to_endian_bytes(endian));
        tiff.extend([0u8; 4]);
        let exif_entries: u16 = 1;
        tiff.extend(exif_entries.to_endian_bytes(endian));
        let value_offset: u32 = 26 + 2 + 12 + 4;
        tiff.extend(DATE_TIME_ORIGINAL_TAG.to_endian_bytes(endian));
        tiff.extend(ASCII_TYPE.to_endian_bytes(endian));
        tiff.extend(EXIF_DATE_LENGTH.to_endian_bytes(endian));
        tiff.extend(value_offset.to_endian_bytes(endian));
        tiff.extend([0u8; 4]);
        tiff.extend(b"2026:12:01 17:42:08\0");
        tiff
    }

    trait EndianBytes {
        fn to_endian_bytes(self, endian: Endian) -> Vec<u8>;
    }

    impl EndianBytes for u16 {
        fn to_endian_bytes(self, endian: Endian) -> Vec<u8> {
            match endian {
                Endian::Little => self.to_le_bytes().to_vec(),
                Endian::Big => self.to_be_bytes().to_vec(),
            }
        }
    }

    impl EndianBytes for u32 {
        fn to_endian_bytes(self, endian: Endian) -> Vec<u8> {
            match endian {
                Endian::Little => self.to_le_bytes().to_vec(),
                Endian::Big => self.to_be_bytes().to_vec(),
            }
        }
    }

    fn jpeg_with_exif(tiff: &[u8]) -> Vec<u8> {
        let mut jpeg_bytes = vec![0xff, 0xd8];
        jpeg_bytes.extend([0xff, 0xe1]);
        let length = 6 + tiff.len() + 2;
        jpeg_bytes.extend((length as u16).to_be_bytes());
        jpeg_bytes.extend(EXIF_APP1_SIGNATURE);
        jpeg_bytes.extend(tiff);
        jpeg_bytes.extend([0xff, 0xd9]);
        jpeg_bytes
    }

    #[test]
    fn patches_the_exif_capture_time_in_place_in_both_endians() {
        for endian in [Endian::Little, Endian::Big] {
            let tiff = sample_tiff_with_capture_time(endian);
            let mut jpeg_bytes = jpeg_with_exif(&tiff);

            let after =
                NaiveDateTime::parse_from_str("2026-12-02 09:30:00", "%Y-%m-%d %H:%M:%S").unwrap();
            assert!(patch_exif_capture_times(&mut jpeg_bytes, after));

            assert!(jpeg_bytes.ends_with(b"2026:12:02 09:30:00\0\xff\xd9"));
        }
    }

    #[test]
    fn leaves_a_jpeg_without_an_exif_block_alone() {
        let mut jpeg_bytes = vec![0xff, 0xd8, 0xff, 0xd9];

        let after =
            NaiveDateTime::parse_from_str("2026-12-02 09:30:00", "%Y-%m-%d %H:%M:%S").unwrap();

        assert!(!patch_exif_capture_times(&mut jpeg_bytes, after));
        assert_eq!(jpeg_bytes, vec![0xff, 0xd8, 0xff, 0xd9]);
    }

    #[test]
    fn the_stated_time_stands_unless_it_only_drops_the_cameras_fraction() {
        let whole = at("2026-12-01 17:42:08");
        let camera = whole + chrono::TimeDelta::milliseconds(570);
        let own_fraction = whole + chrono::TimeDelta::milliseconds(200);
        let other_second = at("2026-12-01 17:42:09");
        let cases = [
            (Some(whole), Some(camera), Some(camera)),
            (Some(own_fraction), Some(camera), Some(own_fraction)),
            (Some(other_second), Some(camera), Some(other_second)),
            (None, Some(camera), Some(camera)),
            (Some(whole), None, Some(whole)),
            (None, None, None),
        ];

        for (stated, camera, expected) in cases {
            let shown = stated_or_camera_time(stated, camera);

            assert_eq!(shown, expected, "{stated:?} over {camera:?}");
        }
    }

    #[test]
    fn a_raw_shift_writes_the_three_dates_to_its_sidecar_and_reads_back() {
        let folder = tempfile::tempdir().unwrap();
        let raw_path = folder.path().join("sample.NEF");
        std::fs::write(&raw_path, b"a raw file").unwrap();

        let before =
            NaiveDateTime::parse_from_str("2026-12-01 17:42:08", "%Y-%m-%d %H:%M:%S").unwrap();
        let shift = shift_capture_time(&raw_path, before, -90).unwrap().unwrap();

        assert_eq!(shift.before, before);
        assert_eq!(shift.after.to_string(), "2026-12-01 17:40:38");
        let sidecar = fs::read_to_string(folder.path().join("sample.xmp")).unwrap();
        assert!(
            sidecar.contains("<exif:DateTimeOriginal>2026-12-01T17:40:38</exif:DateTimeOriginal>")
        );
        assert!(sidecar.contains("<xmp:CreateDate>2026-12-01T17:40:38</xmp:CreateDate>"));
        assert!(
            sidecar.contains("<photoshop:DateCreated>2026-12-01T17:40:38</photoshop:DateCreated>")
        );
        assert_eq!(
            xmp_capture_time(&raw_path).map(|time| time.to_string()),
            Some("2026-12-01 17:40:38".to_owned())
        );
        assert_eq!(
            read_metadata(&parse_xmp(&sidecar).unwrap())
                .fields
                .date_created
                .as_deref(),
            Some("2026-12-01T17:40:38")
        );
    }

    #[test]
    fn a_jpeg_shift_moves_its_exif_and_keeps_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let jpeg_path = folder.path().join("photo.jpg");
        let tiff = sample_tiff_with_capture_time(Endian::Little);
        std::fs::write(&jpeg_path, jpeg_with_exif(&tiff)).unwrap();

        let before =
            NaiveDateTime::parse_from_str("2026-12-01 17:42:08", "%Y-%m-%d %H:%M:%S").unwrap();
        let shift = shift_capture_time(&jpeg_path, before, 3600)
            .unwrap()
            .unwrap();

        assert_eq!(shift.after.to_string(), "2026-12-01 18:42:08");
        let written = fs::read(&jpeg_path).unwrap();
        let segments = jpeg::read_jpeg_segments(&mut &written[..]).unwrap();
        let exif_segment = &segments.segments[0];
        assert!(exif_segment.payload.ends_with(b"2026:12:01 18:42:08\0"));
        assert!(written.ends_with(&[0xff, 0xd9]));
        let metadata = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(
            metadata.fields.date_created.as_deref(),
            Some("2026-12-01T18:42:08")
        );
    }

    #[test]
    fn a_jpeg_shift_keeps_the_modified_time_the_file_had() {
        let folder = tempfile::tempdir().unwrap();
        let jpeg_path = folder.path().join("photo.jpg");
        std::fs::write(
            &jpeg_path,
            jpeg_with_exif(&sample_tiff_with_capture_time(Endian::Little)),
        )
        .unwrap();
        let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        restore_modified_time(&jpeg_path, long_ago);

        shift_capture_time(&jpeg_path, at("2026-12-01 17:42:08"), 3600)
            .unwrap()
            .unwrap();

        assert_eq!(
            fs::metadata(&jpeg_path).unwrap().modified().unwrap(),
            long_ago
        );
    }

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn undoing_a_raw_shift_restores_the_sidecar_dates_exactly_and_keeps_other_properties() {
        let folder = tempfile::tempdir().unwrap();
        let raw_path = folder.path().join("sample.NEF");
        std::fs::write(&raw_path, b"a raw file").unwrap();
        let sidecar = folder.path().join("sample.xmp");
        let mut document = new_document();
        set_simple_date(
            &mut document,
            EXIF_NAMESPACE,
            "exif",
            "DateTimeOriginal",
            "2026-12-01T17:42:08",
        );
        set_simple_date(
            &mut document,
            XMP_NAMESPACE,
            "xmp",
            "CreateDate",
            "2026-12-01T17:00:00",
        );
        std::fs::write(&sidecar, serialize_packet(&document)).unwrap();
        let original = fs::read_to_string(&sidecar).unwrap();

        let shift = shift_capture_time(&raw_path, at("2026-12-01 17:42:08"), 7200)
            .unwrap()
            .unwrap();
        assert_ne!(fs::read_to_string(&sidecar).unwrap(), original);
        undo_capture_time_shift(&raw_path, &shift).unwrap();

        assert_eq!(fs::read_to_string(&sidecar).unwrap(), original);
        let restored = parse_xmp(&fs::read_to_string(&sidecar).unwrap()).unwrap();
        assert_eq!(
            StoredCaptureDates::read_from(&restored),
            StoredCaptureDates {
                exif_date_time_original: Some("2026-12-01T17:42:08".into()),
                xmp_create_date: Some("2026-12-01T17:00:00".into()),
                photoshop_date_created: None,
            }
        );
        redo_capture_time_shift(&raw_path, &shift).unwrap();
        assert_eq!(xmp_capture_time(&raw_path), Some(at("2026-12-01 19:42:08")));
    }

    #[test]
    fn undoing_after_the_sidecar_was_edited_restores_the_dates_and_keeps_the_edit() {
        let folder = tempfile::tempdir().unwrap();
        let raw_path = folder.path().join("sample.NEF");
        std::fs::write(&raw_path, b"a raw file").unwrap();
        let shift = shift_capture_time(&raw_path, at("2026-12-01 17:42:08"), 60)
            .unwrap()
            .unwrap();
        let mut metadata = read_photo_metadata(&raw_path).unwrap();
        metadata.fields.city = Some("Bonn".into());
        crate::photo::write_photo_metadata(&raw_path, &metadata).unwrap();

        undo_capture_time_shift(&raw_path, &shift).unwrap();

        let restored = read_photo_metadata(&raw_path).unwrap();
        assert_eq!(restored.fields.city.as_deref(), Some("Bonn"));
        assert_eq!(restored.fields.date_created, None);
        assert_eq!(xmp_capture_time(&raw_path), None);
    }

    #[test]
    fn a_shift_keeps_the_fraction_of_a_second_in_the_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        let raw_path = folder.path().join("sample.NEF");
        std::fs::write(&raw_path, b"a raw file").unwrap();
        let burst_frame = at("2026-12-01 17:42:08") + chrono::TimeDelta::milliseconds(570);

        let shift = shift_capture_time(&raw_path, burst_frame, 60)
            .unwrap()
            .unwrap();

        assert_eq!(xmp_capture_time(&raw_path), Some(shift.after));
        assert_eq!(
            read_photo_metadata(&raw_path)
                .unwrap()
                .fields
                .date_created
                .as_deref(),
            Some("2026-12-01T17:43:08")
        );
    }

    #[test]
    fn undoing_a_shift_that_created_the_sidecar_removes_it_again() {
        let folder = tempfile::tempdir().unwrap();
        let raw_path = folder.path().join("sample.NEF");
        std::fs::write(&raw_path, b"a raw file").unwrap();

        let shift = shift_capture_time(&raw_path, at("2026-12-01 17:42:08"), 60)
            .unwrap()
            .unwrap();
        assert!(folder.path().join("sample.xmp").exists());
        undo_capture_time_shift(&raw_path, &shift).unwrap();

        assert!(!folder.path().join("sample.xmp").exists());
    }

    #[test]
    fn undoing_a_jpeg_shift_restores_exif_and_xmp_dates() {
        let folder = tempfile::tempdir().unwrap();
        let jpeg_path = folder.path().join("photo.jpg");
        let tiff = sample_tiff_with_capture_time(Endian::Little);
        std::fs::write(&jpeg_path, jpeg_with_exif(&tiff)).unwrap();

        let shift = shift_capture_time(&jpeg_path, at("2026-12-01 17:42:08"), 3600)
            .unwrap()
            .unwrap();
        undo_capture_time_shift(&jpeg_path, &shift).unwrap();

        let restored = fs::read(&jpeg_path).unwrap();
        assert!(
            restored
                .windows(19)
                .any(|window| window == b"2026:12:01 17:42:08")
        );
        assert_eq!(
            read_photo_metadata(&jpeg_path).unwrap().fields.date_created,
            None
        );
    }

    #[test]
    fn a_jpeg_without_a_clock_time_writes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let raw_path = folder.path().join("timeless.NEF");
        std::fs::write(&raw_path, b"a raw file").unwrap();

        let before =
            NaiveDateTime::parse_from_str("2026-12-01 17:42:08", "%Y-%m-%d %H:%M:%S").unwrap();
        let zero = shift_capture_time(&raw_path, before, 0).unwrap();

        assert!(zero.is_none());
        assert!(!folder.path().join("timeless.xmp").exists());
    }

    #[test]
    fn a_rating_given_to_the_sidecar_a_shift_created_goes_with_undo_and_returns_with_redo() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("sample.NEF");
        fs::write(&raw_path, b"a raw file").unwrap();
        let sidecar = directory.path().join("sample.xmp");
        let mut shift = shift_capture_time(&raw_path, at("2026-12-01 17:42:08"), 60)
            .unwrap()
            .unwrap();
        shift
            .rate_the_new_sidecar(&raw_path, Rating::new(3).unwrap())
            .unwrap();

        undo_capture_time_shift(&raw_path, &shift).unwrap();
        assert!(!sidecar.exists());

        redo_capture_time_shift(&raw_path, &shift).unwrap();
        assert_eq!(
            read_photo_metadata(&raw_path).unwrap().rating,
            Rating::new(3).unwrap()
        );
        undo_capture_time_shift(&raw_path, &shift).unwrap();
        assert!(!sidecar.exists());
    }
}
