use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;

use crate::error::Result;
use crate::jpeg::{self, JpegMetadataEmbed};
use crate::paths::{MetadataTarget, is_jpeg_path, metadata_target, sidecar_path_for};
use crate::photo::read_photo_metadata;
use crate::xml::XmlElement;
use crate::xmp::{
    EXIF_NAMESPACE, PHOTOSHOP_NAMESPACE, XMP_NAMESPACE, merge_metadata, new_document, parse_xmp,
    serialize_packet, set_simple_date, simple_date_text,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureTimeShift {
    pub before: NaiveDateTime,
    pub after: NaiveDateTime,
}

const EXIF_APP1_SIGNATURE: &[u8] = b"Exif\0\0";
const ASCII_TYPE: u16 = 2;
const EXIF_DATE_LENGTH: u32 = 20;
const DATE_TIME_ORIGINAL_TAG: u16 = 0x9003;
const DATE_TIME_DIGITIZED_TAG: u16 = 0x9004;
const EXIF_IFD_TAG: u16 = 0x8769;

pub fn sidecar_capture_time(path: &Path) -> Option<NaiveDateTime> {
    let packet = fs::read_to_string(sidecar_path_for(path)).ok()?;
    let document = parse_xmp(&packet).ok()?;
    first_capture_date(&document)?.parse::<NaiveDateTime>().ok()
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
    let shift = CaptureTimeShift {
        before: current,
        after,
    };
    match is_jpeg_path(path) {
        true => shift_in_jpeg(path, shift)?,
        false => shift_in_sidecar(path, shift)?,
    };
    Ok(Some(shift))
}

fn shift_in_sidecar(path: &Path, shift: CaptureTimeShift) -> Result<()> {
    let sidecar = match metadata_target(path) {
        MetadataTarget::Sidecar(sidecar) => sidecar,
        MetadataTarget::Embedded => sidecar_path_for(path),
    };
    let document = match sidecar.exists() {
        true => parse_xmp(&fs::read_to_string(&sidecar)?)?,
        false => new_document(),
    };
    let mut document = document;
    write_capture_dates(&mut document, shift.after);
    write_bytes_atomically(&sidecar, serialize_packet(&document).as_bytes())
}

fn shift_in_jpeg(path: &Path, shift: CaptureTimeShift) -> Result<()> {
    let mut metadata = read_photo_metadata(path)?;
    metadata.fields.date_created = Some(xmp_date(shift.after));
    let mut bytes = fs::read(path)?;
    patch_exif_capture_times(&mut bytes, shift.after);
    let segments = jpeg::read_jpeg_segments(&mut &bytes[..])?;
    let mut document = match segments.xmp_packet() {
        Some(packet) => parse_xmp(&String::from_utf8_lossy(packet))?,
        None => new_document(),
    };
    merge_metadata(&mut document, &metadata);
    write_capture_dates(&mut document, shift.after);
    let embed = JpegMetadataEmbed {
        xmp_packet: serialize_packet(&document).into_bytes(),
        iim_block: crate::iim::encode_iim_merged(&metadata.fields, &concatenated_iim(&segments)?)?,
    };
    let modified = fs::File::open(path)?.metadata()?.modified()?;
    let part_path = part_path_for(path);
    {
        let mut sink = fs::File::create(&part_path)?;
        jpeg::embed_metadata(&mut &bytes[..], &mut sink, &embed)?;
        sink.flush()?;
    }
    fs::rename(&part_path, path)?;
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

fn write_capture_dates(document: &mut XmlElement, after: NaiveDateTime) {
    let date = xmp_date(after);
    set_simple_date(document, EXIF_NAMESPACE, "exif", "DateTimeOriginal", &date);
    set_simple_date(document, XMP_NAMESPACE, "xmp", "CreateDate", &date);
    set_simple_date(
        document,
        PHOTOSHOP_NAMESPACE,
        "photoshop",
        "DateCreated",
        &date,
    );
}

fn first_capture_date(document: &XmlElement) -> Option<String> {
    simple_date_text(document, EXIF_NAMESPACE, "DateTimeOriginal")
        .or_else(|| simple_date_text(document, PHOTOSHOP_NAMESPACE, "DateCreated"))
        .or_else(|| simple_date_text(document, XMP_NAMESPACE, "CreateDate"))
}

fn xmp_date(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn exif_date(time: NaiveDateTime) -> String {
    format!("{}\0", time.format("%Y:%m:%d %H:%M:%S"))
}

#[derive(Debug, Clone, Copy)]
enum Endian {
    Little,
    Big,
}

impl Endian {
    fn of(block: &[u8]) -> Option<Self> {
        match block.get(0..2)? {
            b"II" => Some(Self::Little),
            b"MM" => Some(Self::Big),
            _ => None,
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
    let Some(ifd0) = read_u32(block, endian, 4) else {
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
        let entry = ifd + 2 + position * 12;
        let tag = read_u16(block, endian, entry)?;
        if tag == EXIF_IFD_TAG {
            return read_u32(block, endian, entry + 8);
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
        let entry = ifd + 2 + position * 12;
        if read_u16(block, endian, entry) != Some(tag) {
            continue;
        }
        let value_type = read_u16(block, endian, entry + 2).unwrap_or_default();
        let count = read_u32(block, endian, entry + 4).unwrap_or_default();
        if value_type != ASCII_TYPE || count != EXIF_DATE_LENGTH {
            return false;
        }
        let Some(offset) = read_u32(block, endian, entry + 8) else {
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

fn read_u16(block: &[u8], endian: Endian, at: usize) -> Option<u16> {
    Some(endian.u16(block.get(at..at + 2)?))
}

fn read_u32(block: &[u8], endian: Endian, at: usize) -> Option<u32> {
    Some(endian.u32(block.get(at..at + 4)?))
}

fn exif_payload_mut(bytes: &mut [u8]) -> Option<&mut [u8]> {
    let (start, end) = exif_payload_range(bytes)?;
    bytes.get_mut(start..end)
}

fn exif_payload_range(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut cursor = 2;
    while bytes.get(cursor) == Some(&0xff) {
        let marker = *bytes.get(cursor + 1)?;
        if marker == 0xda || marker == 0xd9 {
            return None;
        }
        let length_bytes = bytes.get(cursor + 2..cursor + 4)?;
        let length = u16::from_be_bytes([length_bytes[0], length_bytes[1]]) as usize;
        let payload = cursor + 4..cursor + 2 + length;
        if marker == 0xe1
            && bytes
                .get(payload.clone())
                .is_some_and(|found| found.starts_with(EXIF_APP1_SIGNATURE))
        {
            return Some((payload.start, payload.end));
        }
        cursor += 2 + length;
    }
    None
}

fn part_path_for(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}.part",
        path.file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default()
    ))
}

fn write_bytes_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let part_path = part_path_for(path);
    {
        let mut sink = fs::File::create(&part_path)?;
        sink.write_all(bytes)?;
        sink.flush()?;
    }
    fs::rename(&part_path, path)?;
    Ok(())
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
            sidecar_capture_time(&raw_path).map(|time| time.to_string()),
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
        assert!(written.ends_with(b"2026:12:01 18:42:08\0\xff\xd9"));
        let metadata = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(
            metadata.fields.date_created.as_deref(),
            Some("2026-12-01T18:42:08")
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
}
