use std::io::{self, Read};

use super::tests_support as support;
use super::*;
use crate::xmp::{PhotoMetadata, packet_for};

const LARGE_SEGMENT_BYTES: usize = 60_000;
const ICC_APP2_SIGNATURE: &[u8] = b"ICC_PROFILE\x00";
const MULTI_PICTURE_APP2_SIGNATURE: &[u8] = b"MPF\x00";
const SCAN_HEADER: [u8; 5] = [0, 4, 1, 0x3f, 0x00];

struct CountingReader<'a> {
    remaining: &'a [u8],
    bytes_read: usize,
}

impl<'a> CountingReader<'a> {
    fn over(bytes: &'a [u8]) -> Self {
        Self {
            remaining: bytes,
            bytes_read: 0,
        }
    }
}

impl Read for CountingReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read_length = self.remaining.read(buffer)?;
        self.bytes_read += read_length;
        Ok(read_length)
    }
}

fn payload_of(signature: &[u8], size: usize) -> Vec<u8> {
    let mut payload = signature.to_vec();
    payload.resize(size, 0xab);
    payload
}

fn metadata_embed() -> JpegMetadataEmbed {
    let mut metadata = PhotoMetadata::default();
    metadata.fields.city = Some("Göteborg".to_owned());
    JpegMetadataEmbed {
        xmp_packet: packet_for(&metadata).into_bytes(),
        iim_block: crate::iim::encode_iim(&metadata.fields).unwrap(),
    }
}

fn jpeg_with_large_segments_before_the_metadata() -> (Vec<u8>, usize) {
    let embed = metadata_embed();
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    support::push_segment(
        &mut jpeg,
        0xe1,
        &payload_of(EXIF_APP1_SIGNATURE, LARGE_SEGMENT_BYTES),
    );
    support::push_segment(
        &mut jpeg,
        0xe2,
        &payload_of(ICC_APP2_SIGNATURE, LARGE_SEGMENT_BYTES),
    );
    support::push_segment(
        &mut jpeg,
        0xe2,
        &payload_of(MULTI_PICTURE_APP2_SIGNATURE, LARGE_SEGMENT_BYTES),
    );
    support::push_segment(&mut jpeg, 0xdb, &[7; 130]);
    let mut xmp_payload = XMP_APP1_SIGNATURE.to_vec();
    xmp_payload.extend_from_slice(&embed.xmp_packet);
    support::push_segment(&mut jpeg, 0xe1, &xmp_payload);
    let mut photoshop_payload = PHOTOSHOP_SIGNATURE.to_vec();
    photoshop_payload.extend(crate::iim::encode_irb(&[crate::iim::iim_resource(
        &embed.iim_block,
    )]));
    support::push_segment(&mut jpeg, 0xed, &photoshop_payload);
    support::push_segment(&mut jpeg, 0xc4, &[3; 200]);
    let scan_header_start = jpeg.len();
    support::push_segment(&mut jpeg, 0xda, &SCAN_HEADER);
    jpeg.extend(std::iter::repeat_n(0x55, 5_000));
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    (jpeg, scan_header_start)
}

#[test]
fn reads_xmp_and_iptc_that_follow_large_exif_icc_and_multi_picture_segments() {
    let (jpeg, _) = jpeg_with_large_segments_before_the_metadata();
    let everything = read_jpeg_segments(&jpeg[..]).unwrap();

    let metadata_only = read_jpeg_metadata_segments(&jpeg[..]).unwrap();

    assert_eq!(metadata_only.xmp_packet(), everything.xmp_packet());
    assert!(metadata_only.xmp_packet().is_some());
    assert_eq!(
        metadata_only.photoshop_resources().unwrap(),
        everything.photoshop_resources().unwrap()
    );
    assert!(!metadata_only.photoshop_resources().unwrap().is_empty());
}

#[test]
fn keeps_only_the_xmp_and_photoshop_segments() {
    let (jpeg, _) = jpeg_with_large_segments_before_the_metadata();

    let metadata_only = read_jpeg_metadata_segments(&jpeg[..]).unwrap();

    let kept_markers: Vec<u8> = metadata_only
        .segments
        .iter()
        .map(|segment| segment.marker)
        .collect();
    assert_eq!(kept_markers, vec![0xe1, 0xed]);
}

#[test]
fn stops_reading_where_the_scan_begins() {
    let (jpeg, scan_header_start) = jpeg_with_large_segments_before_the_metadata();
    let mut source = CountingReader::over(&jpeg);

    read_jpeg_metadata_segments(&mut source).unwrap();

    assert_eq!(source.bytes_read, scan_header_start + 2);
}

#[test]
fn finds_the_xmp_after_an_exif_segment_that_shares_its_marker() {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe1, &payload_of(b"Exif\0\0", 40));
    let mut xmp_payload = XMP_APP1_SIGNATURE.to_vec();
    xmp_payload.extend_from_slice(b"<packet/>");
    support::push_segment(&mut jpeg, 0xe1, &xmp_payload);
    support::push_segment(&mut jpeg, 0xda, &SCAN_HEADER);
    jpeg.extend_from_slice(&[0xff, 0xd9]);

    let metadata_only = read_jpeg_metadata_segments(&jpeg[..]).unwrap();

    assert_eq!(metadata_only.xmp_packet(), Some(&b"<packet/>"[..]));
}

#[test]
fn an_app1_or_app13_shorter_than_its_signature_is_skipped() {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe1, b"short");
    support::push_segment(&mut jpeg, 0xed, b"Photo");
    support::push_segment(&mut jpeg, 0xda, &SCAN_HEADER);

    let metadata_only = read_jpeg_metadata_segments(&jpeg[..]).unwrap();

    assert!(metadata_only.segments.is_empty());
}

#[test]
fn a_jpeg_ending_before_its_scan_reports_the_end_of_image() {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    jpeg.extend_from_slice(&[0xff, 0xd9]);

    let metadata_only = read_jpeg_metadata_segments(&jpeg[..]).unwrap();

    assert!(metadata_only.ended_at_eoi);
}

#[test]
fn a_truncated_skipped_segment_is_a_damaged_jpeg() {
    let (jpeg, _) = jpeg_with_large_segments_before_the_metadata();
    let inside_the_exif_segment = &jpeg[..2 + 18 + 4 + LARGE_SEGMENT_BYTES / 2];

    let failure = read_jpeg_metadata_segments(inside_the_exif_segment);

    assert!(matches!(failure.unwrap_err(), MetaError::JpegCorrupt(_)));
}

#[test]
fn a_truncated_xmp_segment_is_a_damaged_jpeg() {
    let (jpeg, _) = jpeg_with_large_segments_before_the_metadata();
    let xmp_start = jpeg
        .windows(XMP_APP1_SIGNATURE.len())
        .position(|window| window == XMP_APP1_SIGNATURE)
        .unwrap();

    let failure = read_jpeg_metadata_segments(&jpeg[..xmp_start + 20]);

    assert!(matches!(failure.unwrap_err(), MetaError::JpegCorrupt(_)));
}

#[test]
fn a_file_that_is_not_a_jpeg_is_rejected() {
    let failure = read_jpeg_metadata_segments(&b"BM\x00\x00"[..]);

    assert!(matches!(failure.unwrap_err(), MetaError::JpegCorrupt(_)));
}

#[test]
fn a_segment_declaring_a_length_below_its_own_field_is_rejected() {
    let jpeg = [0xff, 0xd8, 0xff, 0xe1, 0x00, 0x01];

    let failure = read_jpeg_metadata_segments(&jpeg[..]);

    assert!(matches!(failure.unwrap_err(), MetaError::JpegCorrupt(_)));
}

#[test]
fn a_jpeg_file_with_large_segments_before_its_metadata_reads_back_its_city() {
    let (jpeg, _) = jpeg_with_large_segments_before_the_metadata();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("large.jpg");
    std::fs::write(&path, jpeg).unwrap();

    let metadata = crate::photo::read_photo_metadata(&path).unwrap();

    assert_eq!(metadata.fields.city.as_deref(), Some("Göteborg"));
}
