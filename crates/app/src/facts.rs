use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use photorig_core::{
    CameraInfo, ImageRecord, Orientation, Rating, ShootingData, is_picture_path, is_video_path,
};
use photorig_meta::{Crop, camera_crop};
use photorig_preview::{CaptureHeader, MovieInfo, RawInfo};

use crate::picture_file;

const JPEG_HEADER_BYTES: u64 = 256 * 1024;
const MARKER_PREFIX: u8 = 0xff;
const START_OF_IMAGE: [u8; 2] = [MARKER_PREFIX, 0xd8];
const APP1_MARKER: u8 = 0xe1;
const START_OF_SCAN_MARKER: u8 = 0xda;
const END_OF_IMAGE_MARKER: u8 = 0xd9;
const TEM_MARKER: u8 = 0x01;
const RESTART_MARKERS: std::ops::RangeInclusive<u8> = 0xd0..=0xd7;
const SEGMENT_LENGTH_BYTES: usize = 2;
const SYNTHETIC_CAMERAS: [&str; 3] = ["NIKON Z 6", "NIKON D5", "NIKON D750"];

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CaptureFacts {
    pub(crate) capture_time: Option<NaiveDateTime>,
    pub(crate) camera: CameraInfo,
    pub(crate) orientation: Orientation,
    pub(crate) shooting: ShootingData,
    pub(crate) camera_crop: Option<Crop>,
}

impl CaptureFacts {
    pub(crate) fn taken_from(record: ImageRecord) -> Self {
        Self {
            capture_time: record.capture_time,
            camera: record.camera,
            orientation: record.orientation,
            shooting: record.shooting,
            camera_crop: None,
        }
    }

    pub(crate) fn apply_to(self, record: &mut ImageRecord) {
        record.capture_time = self.capture_time;
        record.camera = self.camera;
        record.orientation = self.orientation;
        record.shooting = self.shooting;
    }
}

#[derive(Default)]
pub(crate) struct CaptureFactsAndRating {
    pub(crate) facts: CaptureFacts,
    pub(crate) in_camera_rating: Option<Rating>,
}

impl From<CaptureFacts> for CaptureFactsAndRating {
    fn from(facts: CaptureFacts) -> Self {
        Self {
            facts,
            in_camera_rating: None,
        }
    }
}

pub(crate) fn read_capture_facts(path: &Path) -> CaptureFacts {
    read_capture_facts_and_rating(path).facts
}

pub(crate) fn read_capture_facts_and_rating(path: &Path) -> CaptureFactsAndRating {
    let mut read = match (is_jpeg(path), is_video_path(path), is_picture_path(path)) {
        (true, ..) => read_jpeg_exif(path).map(|exif| facts_from(exif).into()),
        (_, true, _) => read_movie_info(path).map(|movie| facts_from_movie(movie).into()),
        (_, _, true) => read_picture_exif(path).map(|exif| facts_from(exif).into()),
        (false, false, false) => read_raw_facts(path),
    }
    .unwrap_or_default();
    if !is_jpeg(path) {
        let stated = photorig_meta::xmp_capture_time(path);
        let of_the_camera = read.facts.capture_time;
        read.facts.capture_time = photorig_meta::stated_or_camera_time(stated, of_the_camera);
    }
    read
}

pub(crate) fn read_movie_info(video: &Path) -> Option<MovieInfo> {
    let mut file = File::open(video).ok()?;
    MovieInfo::from_reader(&mut file).ok()
}

fn facts_from_movie(movie: MovieInfo) -> CaptureFacts {
    CaptureFacts {
        capture_time: movie.capture_time(),
        camera: movie.camera,
        ..CaptureFacts::default()
    }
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
        camera_crop: None,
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
        camera_crop: None,
    }
}

fn read_picture_exif(path: &Path) -> Option<RawInfo> {
    Some(picture_file::header_of(path).ok()?.exif)
}

pub(crate) fn read_camera_crop(path: &Path) -> Option<Crop> {
    let is_raw = !is_jpeg(path) && !is_video_path(path) && !is_picture_path(path);
    is_raw
        .then(|| read_raw_facts(path))
        .flatten()
        .and_then(|read| read.facts.camera_crop)
}

fn read_raw_facts(path: &Path) -> Option<CaptureFactsAndRating> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let header = CaptureHeader::from_reader(&mut file).ok()?;
    let camera_crop = header
        .may_be_framed
        .then(|| {
            let info = RawInfo::from_reader(&mut file).ok()?;
            camera_crop(path, &mut file, &info)
        })
        .flatten();
    Some(CaptureFactsAndRating {
        facts: CaptureFacts {
            capture_time: header.capture_time,
            camera: header.camera,
            orientation: header.orientation,
            shooting: header.shooting,
            camera_crop,
        },
        in_camera_rating: header.in_camera_rating,
    })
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
    if !append_start_of_image(source, &mut header) {
        return header;
    }
    while let Some(marker) = append_marker_after_fill_bytes(source, &mut header) {
        if marker == START_OF_SCAN_MARKER || marker == END_OF_IMAGE_MARKER {
            break;
        }
        if has_no_length(marker) {
            continue;
        }
        if append_segment_body(source, &mut header).is_none() {
            break;
        }
    }
    header
}

fn append_start_of_image(source: &mut impl Read, header: &mut Vec<u8>) -> bool {
    append_next(source, START_OF_IMAGE.len(), header) && header.as_slice() == START_OF_IMAGE
}

fn append_marker_after_fill_bytes(source: &mut impl Read, header: &mut Vec<u8>) -> Option<u8> {
    if append_byte(source, header)? != MARKER_PREFIX {
        return None;
    }
    loop {
        let byte = append_byte(source, header)?;
        if byte != MARKER_PREFIX {
            return Some(byte);
        }
    }
}

fn has_no_length(marker: u8) -> bool {
    marker == TEM_MARKER || RESTART_MARKERS.contains(&marker)
}

fn append_segment_body(source: &mut impl Read, header: &mut Vec<u8>) -> Option<()> {
    let length_high = append_byte(source, header)?;
    let length_low = append_byte(source, header)?;
    let length = usize::from(u16::from_be_bytes([length_high, length_low]));
    let payload_length = length.checked_sub(SEGMENT_LENGTH_BYTES)?;
    append_next(source, payload_length, header).then_some(())
}

fn append_byte(source: &mut impl Read, header: &mut Vec<u8>) -> Option<u8> {
    let mut byte = [0u8; 1];
    source.read_exact(&mut byte).ok()?;
    header.push(byte[0]);
    Some(byte[0])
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
    while jpeg.get(position) == Some(&MARKER_PREFIX) {
        let (marker, length_position) = marker_after_fill_bytes(jpeg, position)?;
        if marker == START_OF_SCAN_MARKER {
            break;
        }
        let length_bytes = jpeg.get(length_position..length_position + SEGMENT_LENGTH_BYTES)?;
        let segment_length = usize::from(u16::from_be_bytes(length_bytes.try_into().ok()?));
        let payload =
            jpeg.get(length_position + SEGMENT_LENGTH_BYTES..length_position + segment_length)?;
        if marker == APP1_MARKER
            && let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
        {
            return Some(tiff);
        }
        position = length_position + segment_length;
    }
    None
}

fn marker_after_fill_bytes(jpeg: &[u8], prefix_position: usize) -> Option<(u8, usize)> {
    let mut marker_position = prefix_position + 1;
    while jpeg.get(marker_position) == Some(&MARKER_PREFIX) {
        marker_position += 1;
    }
    Some((*jpeg.get(marker_position)?, marker_position + 1))
}

#[cfg(test)]
pub(crate) mod tests {
    use photorig_preview::{RgbaImage, jpeg_frame_size};

    use super::*;
    use crate::picture_file::tests::png_of;

    const MAKE_TAG: u16 = 0x010F;
    const MODEL_TAG: u16 = 0x0110;
    const ORIENTATION_TAG: u16 = 0x0112;
    const CAPTURE_TIME_TAG: u16 = 0x9003;
    const XMP_PACKET_TAG: u16 = 0x02BC;

    // ISO/IEC 23008-12: a HEIF that lists no items, so it holds no stamp either.
    pub(crate) const BARE_HEIF: &[u8] =
        b"\0\0\0\x10ftypheic\0\0\0\0\0\0\0\x1ameta\0\0\0\0\0\0\0\x0eiinf\0\0\0\0\0\0";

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

    pub(crate) fn dng_stating_only_its_orientation(orientation: u16) -> Vec<u8> {
        let mut dng = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        dng.extend(u32::from(orientation).to_le_bytes());
        dng.extend([0; 4]);
        dng
    }

    pub(crate) const FRAMED_IN_THE_MIDDLE: Crop = Crop {
        left: 0.2,
        top: 0.1,
        right: 0.8,
        bottom: 0.9,
        angle_degrees: 0.0,
    };

    pub(crate) fn dng_framed_in_the_middle(orientation: u16) -> Vec<u8> {
        let grey = RgbaImage {
            width: 600,
            height: 400,
            pixels: [90, 90, 90, 255].repeat(600 * 400),
        };
        let preview = photorig_preview::encode_jpeg(&grey, 80).unwrap();
        let entry_count: u16 = 6;
        let size_start = 8 + 2 + u32::from(entry_count) * 12 + 4;
        let user_crop_start = size_start + 8;
        let preview_start = user_crop_start + 32;
        let mut dng = b"II*\0\x08\0\0\0".to_vec();
        dng.extend(entry_count.to_le_bytes());
        for (tag, kind, count, value) in [
            (ORIENTATION_TAG, 3u16, 1, u32::from(orientation)),
            (0x0201, 4, 1, preview_start),
            (0x0202, 4, 1, preview.len() as u32),
            (0xC612, 1, 4, u32::from_le_bytes([1, 4, 0, 0])),
            (0xC620, 4, 2, size_start),
            (0xC7B5, 5, 4, user_crop_start),
        ] {
            dng.extend(tag.to_le_bytes());
            dng.extend(kind.to_le_bytes());
            dng.extend(u32::to_le_bytes(count));
            dng.extend(value.to_le_bytes());
        }
        dng.extend([0; 4]);
        dng.extend([600u32, 400].map(u32::to_le_bytes).concat());
        let top_left_bottom_right: [u32; 4] = [1, 2, 9, 8];
        for tenths in top_left_bottom_right {
            dng.extend([tenths, 10].map(u32::to_le_bytes).concat());
        }
        dng.extend(preview);
        dng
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
    fn fill_bytes_before_a_marker_do_not_desynchronize_the_header() {
        let whole = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1);
        let mut padded = whole[..2].to_vec();
        padded.extend([0xff, 0xff, 0xff]);
        padded.extend(&whole[3..]);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        std::fs::write(&path, &padded).unwrap();

        let header = read_jpeg_header(&path).unwrap();

        assert_eq!(header[header.len() - 2..], [0xff, 0xda]);
        assert_eq!(header.len(), padded.len() - scan_and_trailer_len(&padded));
        assert_eq!(
            read_capture_facts(&path).camera.model.as_deref(),
            Some("NIKON D5")
        );
        assert_eq!(jpeg_frame_size(&header), Some((48, 32)));
    }

    fn scan_and_trailer_len(jpeg: &[u8]) -> usize {
        let scan_marker = jpeg
            .windows(2)
            .position(|pair| pair == [0xff, 0xda])
            .unwrap();
        jpeg.len() - scan_marker - 2
    }

    #[test]
    fn bytes_that_do_not_start_with_the_start_of_image_marker_are_not_walked() {
        let mut source = &b"AB\xff\xe1\x00\x04xx\xff\xda"[..];

        let header = read_segments_through_the_scan_marker(&mut source);

        assert_eq!(header, b"AB");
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

    #[test]
    fn a_pngs_capture_time_and_camera_are_read_from_its_exif() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.png");
        let exif = exif_tiff("NIKON Z 6", "2026:12:01 10:00:00", 6);
        std::fs::write(&path, png_of((60, 40), &[9, 9, 9], None, Some(&exif))).unwrap();

        let facts = read_capture_facts(&path);

        let capture_time = facts.capture_time.map(|time| time.to_string());
        assert_eq!(capture_time.as_deref(), Some("2026-12-01 10:00:00"));
        assert_eq!(facts.camera.model.as_deref(), Some("NIKON Z 6"));
        assert_eq!(facts.orientation, Orientation::Rotate90);
    }
}
