use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use photorig_core::{CameraInfo, ImageRecord, Orientation, ShootingData};
use photorig_preview::RawInfo;

const JPEG_HEADER_BYTES: u64 = 256 * 1024;
// ITU-T T.81 Annex B: every marker starts with 0xFF; TEM and RST0–7 carry no length.
const MARKER_PREFIX: u8 = 0xff;
const START_OF_SCAN_MARKER: u8 = 0xda;
const END_OF_IMAGE_MARKER: u8 = 0xd9;
const TEM_MARKER: u8 = 0x01;
const RESTART_MARKERS: std::ops::RangeInclusive<u8> = 0xd0..=0xd7;
const MARKER_BYTES: usize = 2;
const SEGMENT_LENGTH_BYTES: usize = 2;
const SYNTHETIC_CAMERAS: [&str; 3] = ["NIKON Z 6", "NIKON D5", "NIKON D750"];

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CaptureFacts {
    pub(crate) capture_time: Option<NaiveDateTime>,
    pub(crate) camera: CameraInfo,
    pub(crate) orientation: Orientation,
    pub(crate) shooting: ShootingData,
}

impl CaptureFacts {
    pub(crate) fn taken_from(record: ImageRecord) -> Self {
        Self {
            capture_time: record.capture_time,
            camera: record.camera,
            orientation: record.orientation,
            shooting: record.shooting,
        }
    }

    pub(crate) fn apply_to(self, record: &mut ImageRecord) {
        record.capture_time = self.capture_time;
        record.camera = self.camera;
        record.orientation = self.orientation;
        record.shooting = self.shooting;
    }
}

pub(crate) fn read_capture_facts(path: &Path) -> CaptureFacts {
    let info = match is_jpeg(path) {
        true => read_jpeg_exif(path),
        false => read_raw_header(path),
    };
    let mut facts = info.map(facts_from).unwrap_or_default();
    if !is_jpeg(path)
        && let Some(shifted) = photorig_meta::sidecar_capture_time(path)
    {
        facts.capture_time = Some(shifted);
    }
    facts
}

pub(crate) fn synthetic_capture_facts(index: u32) -> CaptureFacts {
    let first_frame =
        NaiveDate::from_ymd_opt(2026, 12, 1).and_then(|day| day.and_hms_opt(14, 0, 0));
    CaptureFacts {
        capture_time: first_frame.map(|start| start + TimeDelta::seconds(i64::from(index) * 3)),
        camera: CameraInfo {
            model: Some(SYNTHETIC_CAMERAS[(index / 4 % 7) as usize % 3].into()),
            serial: None,
        },
        orientation: Orientation::Normal,
        shooting: ShootingData::default(),
    }
}

pub(crate) fn is_jpeg(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg")
    })
}

pub(crate) fn jpeg_exif(jpeg: &[u8]) -> Option<RawInfo> {
    RawInfo::from_bytes(exif_tiff_block(jpeg)?).ok()
}

fn facts_from(info: RawInfo) -> CaptureFacts {
    CaptureFacts {
        capture_time: info.capture_time,
        camera: info.camera,
        orientation: info.orientation,
        shooting: info.shooting,
    }
}

fn read_raw_header(path: &Path) -> Option<RawInfo> {
    let mut file = BufReader::new(File::open(path).ok()?);
    RawInfo::from_reader(&mut file).ok()
}

fn read_jpeg_exif(path: &Path) -> Option<RawInfo> {
    jpeg_exif(&read_jpeg_header(path)?)
}

pub(crate) fn read_jpeg_header(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut source = BufReader::new(file).take(JPEG_HEADER_BYTES);
    Some(read_segments_through_the_scan_marker(&mut source))
}

fn read_segments_through_the_scan_marker(source: &mut impl Read) -> Vec<u8> {
    let mut header = Vec::new();
    if !append_next(source, MARKER_BYTES, &mut header) {
        return header;
    }
    while append_next(source, MARKER_BYTES, &mut header) {
        let marker_start = header.len() - MARKER_BYTES;
        let (prefix, marker) = (header[marker_start], header[marker_start + 1]);
        if prefix != MARKER_PREFIX
            || marker == START_OF_SCAN_MARKER
            || marker == END_OF_IMAGE_MARKER
        {
            break;
        }
        if has_no_length(marker) {
            continue;
        }
        if !append_segment_body(source, &mut header) {
            break;
        }
    }
    header
}

fn has_no_length(marker: u8) -> bool {
    marker == TEM_MARKER || RESTART_MARKERS.contains(&marker)
}

fn append_segment_body(source: &mut impl Read, header: &mut Vec<u8>) -> bool {
    if !append_next(source, SEGMENT_LENGTH_BYTES, header) {
        return false;
    }
    let length_start = header.len() - SEGMENT_LENGTH_BYTES;
    let length = u16::from_be_bytes([header[length_start], header[length_start + 1]]);
    match usize::from(length).checked_sub(SEGMENT_LENGTH_BYTES) {
        Some(payload_length) => append_next(source, payload_length, header),
        None => false,
    }
}

fn append_next(source: &mut impl Read, byte_count: usize, header: &mut Vec<u8>) -> bool {
    let appended = source
        .by_ref()
        .take(byte_count as u64)
        .read_to_end(header)
        .unwrap_or(0);
    appended == byte_count
}

fn exif_tiff_block(jpeg: &[u8]) -> Option<&[u8]> {
    let mut position = 2;
    while jpeg.get(position) == Some(&0xff) {
        let marker = *jpeg.get(position + 1)?;
        if marker == 0xda {
            break;
        }
        let length_bytes = jpeg.get(position + 2..position + 4)?;
        let segment_length = usize::from(u16::from_be_bytes(length_bytes.try_into().ok()?));
        let payload = jpeg.get(position + 4..position + 2 + segment_length)?;
        if marker == 0xe1
            && let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
        {
            return Some(tiff);
        }
        position += 2 + segment_length;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use photorig_preview::{RgbaImage, jpeg_frame_size};

    use super::*;

    const MAKE_TAG: u16 = 0x010F;
    const MODEL_TAG: u16 = 0x0110;
    const ORIENTATION_TAG: u16 = 0x0112;
    const CAPTURE_TIME_TAG: u16 = 0x9003;
    const XMP_PACKET_TAG: u16 = 0x02BC;

    pub(crate) fn jpeg_taken_with(model: &str, capture_time: &str, orientation: u16) -> Vec<u8> {
        let grey = RgbaImage {
            width: 48,
            height: 32,
            pixels: [90, 90, 90, 255].repeat(48 * 32),
        };
        let jpeg = photorig_preview::encode_jpeg(&grey, 80).unwrap();
        let tiff = exif_tiff(model, capture_time, orientation);
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend([0xff, 0xe1]);
        with_exif.extend((tiff.len() as u16 + 8).to_be_bytes());
        with_exif.extend(b"Exif\0\0");
        with_exif.extend(tiff);
        with_exif.extend(&jpeg[2..]);
        with_exif
    }

    pub(crate) fn exif_tiff(model: &str, capture_time: &str, orientation: u16) -> Vec<u8> {
        exif_tiff_with_xmp_packet(None, model, capture_time, orientation, None)
    }

    pub(crate) fn nef_rated_in_camera(model: &str, capture_time: &str, stars: u8) -> Vec<u8> {
        let packet = format!(
            "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"><xmp:CreatorTool>NIKON Z 6 Ver.03.40</xmp:CreatorTool><xmp:Rating>{stars}</xmp:Rating> </rdf:Description></rdf:RDF></x:xmpmeta>"
        );
        exif_tiff_with_xmp_packet(
            Some("NIKON CORPORATION"),
            model,
            capture_time,
            1,
            Some(&packet),
        )
    }

    fn exif_tiff_with_xmp_packet(
        make: Option<&str>,
        model: &str,
        capture_time: &str,
        orientation: u16,
        xmp_packet: Option<&str>,
    ) -> Vec<u8> {
        let make = make.map(|make| format!("{make}\0")).unwrap_or_default();
        let model = format!("{model}\0");
        let capture_time = format!("{capture_time}\0");
        let entry_count = 3 + u32::from(!make.is_empty()) + u32::from(xmp_packet.is_some());
        let texts_start: u32 = 8 + 2 + entry_count * 12 + 4;
        let model_start = texts_start + make.len() as u32;
        let capture_time_start = model_start + model.len() as u32;
        let packet_start = capture_time_start + capture_time.len() as u32;
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend((entry_count as u16).to_le_bytes());
        let mut entry = |tag: u16, kind: u16, count: u32, value: u32| {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(count.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        };
        if !make.is_empty() {
            entry(MAKE_TAG, 2, make.len() as u32, texts_start);
        }
        entry(MODEL_TAG, 2, model.len() as u32, model_start);
        entry(ORIENTATION_TAG, 3, 1, u32::from(orientation));
        if let Some(packet) = xmp_packet {
            entry(XMP_PACKET_TAG, 7, packet.len() as u32, packet_start);
        }
        entry(
            CAPTURE_TIME_TAG,
            2,
            capture_time.len() as u32,
            capture_time_start,
        );
        tiff.extend([0; 4]);
        tiff.extend(make.bytes());
        tiff.extend(model.bytes());
        tiff.extend(capture_time.bytes());
        tiff.extend(xmp_packet.unwrap_or_default().bytes());
        tiff
    }

    struct CountingReader<'a> {
        remaining: &'a [u8],
        bytes_read: usize,
    }

    impl Read for CountingReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let read_length = self.remaining.read(buffer)?;
            self.bytes_read += read_length;
            Ok(read_length)
        }
    }

    fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
        let mut segment = vec![0xff, marker];
        segment.extend(((payload.len() + 2) as u16).to_be_bytes());
        segment.extend(payload);
        segment
    }

    #[test]
    fn the_header_ends_at_the_scan_marker_and_still_holds_the_exif_and_frame_size() {
        let mut jpeg = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 6);
        jpeg.extend(vec![0x55; 1_000_000]);
        let mut source = CountingReader {
            remaining: &jpeg,
            bytes_read: 0,
        };

        let header = read_segments_through_the_scan_marker(&mut source);

        assert_eq!(header[header.len() - 2..], [0xff, 0xda]);
        assert_eq!(source.bytes_read, header.len());
        assert_eq!(
            jpeg_exif(&header).unwrap().camera.model.as_deref(),
            Some("NIKON D5")
        );
        assert_eq!(jpeg_frame_size(&header), Some((48, 32)));
    }

    #[test]
    fn a_header_that_never_reaches_the_scan_is_cut_at_the_size_cap() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        let mut jpeg = vec![0xff, 0xd8];
        for _ in 0..10 {
            jpeg.extend(segment(0xeb, &vec![0; 60_000]));
        }
        jpeg.extend(&jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1)[2..]);
        std::fs::write(&path, jpeg).unwrap();

        let header = read_jpeg_header(&path).unwrap();

        assert!(header.len() as u64 <= JPEG_HEADER_BYTES);
        assert_eq!(read_capture_facts(&path), CaptureFacts::default());
    }

    #[test]
    fn a_header_cut_short_in_a_segment_gives_what_was_there_and_no_facts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        let whole = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1);
        std::fs::write(&path, &whole[..30]).unwrap();

        let header = read_jpeg_header(&path).unwrap();

        assert_eq!(header, whole[..30]);
        assert_eq!(read_capture_facts(&path), CaptureFacts::default());
    }

    #[test]
    fn a_file_that_is_not_a_jpeg_gives_no_facts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        std::fs::write(&path, b"not a jpeg at all").unwrap();

        assert_eq!(read_capture_facts(&path), CaptureFacts::default());
    }

    #[test]
    fn a_jpeg_ending_before_a_scan_gives_a_header_ending_at_the_end_of_image() {
        let mut source = &b"\xff\xd8\xff\xd9\x00\x00"[..];

        let header = read_segments_through_the_scan_marker(&mut source);

        assert_eq!(header, b"\xff\xd8\xff\xd9");
    }

    #[test]
    fn reads_time_camera_and_orientation_from_a_jpeg() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        std::fs::write(&path, jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 6)).unwrap();

        let facts = read_capture_facts(&path);

        assert_eq!(facts.camera.model.as_deref(), Some("NIKON D5"));
        assert_eq!(facts.orientation, Orientation::Rotate90);
        assert_eq!(
            facts.capture_time.map(|time| time.to_string()).as_deref(),
            Some("2026-12-01 17:42:08")
        );
    }

    #[test]
    fn a_file_without_exif_has_no_facts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.NEF");
        std::fs::write(&path, b"nothing here").unwrap();

        assert_eq!(read_capture_facts(&path), CaptureFacts::default());
    }
}
