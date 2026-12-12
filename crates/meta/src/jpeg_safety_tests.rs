use super::tests_support as support;
use super::*;
use crate::xmp::{PhotoMetadata, packet_for};

const EXTENSION_APP1_SIGNATURE: &[u8] = b"http://ns.adobe.com/xmp/extension/\x00";

fn embed_with(jpeg: &[u8], xmp_packet: Vec<u8>, iim_block: Vec<u8>) -> Result<Vec<u8>> {
    let mut sink = Vec::new();
    let embed = JpegMetadataEmbed {
        xmp_packet,
        iim_block,
    };
    embed_metadata(&mut &jpeg[..], &mut sink, &embed)?;
    Ok(sink)
}

fn small_packet() -> Vec<u8> {
    packet_for(&PhotoMetadata::default()).into_bytes()
}

fn segment_kinds(jpeg: &[u8]) -> Vec<&'static str> {
    read_jpeg_segments(&mut &jpeg[..])
        .unwrap()
        .segments
        .iter()
        .map(|segment| match segment.marker {
            0xe0 => "jfif",
            0xe1 if is_exif_app1(segment) => "exif",
            0xe1 if is_xmp_app1(segment) => "xmp",
            0xe1 if segment.payload.starts_with(EXTENSION_APP1_SIGNATURE) => "extended-xmp",
            0xed => "photoshop",
            0xdb => "quantization",
            0xda => "scan",
            _ => "other",
        })
        .collect()
}

fn big_resource(id: u16, bytes: usize) -> ImageResource {
    ImageResource {
        id,
        name: Vec::new(),
        data: (0..bytes).map(|index| (index % 251) as u8).collect(),
    }
}

fn jpeg_with_photoshop_blocks(blocks: &[&[u8]]) -> Vec<u8> {
    let mut jpeg = vec![0xff, 0xd8];
    for block in blocks {
        let mut payload = PHOTOSHOP_SIGNATURE.to_vec();
        payload.extend_from_slice(block);
        support::push_segment(&mut jpeg, 0xed, &payload);
    }
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    jpeg
}

#[test]
fn a_photoshop_resource_split_across_app13_segments_reads_back_whole() {
    let resource = big_resource(0x0305, 100_000);
    let irb = crate::iim::encode_irb(std::slice::from_ref(&resource));
    let (first_half, second_half) = irb.split_at(60_000);
    let jpeg = jpeg_with_photoshop_blocks(&[first_half, second_half]);

    let segments = read_jpeg_segments(&mut &jpeg[..]).unwrap();

    assert_eq!(segments.photoshop_resources().unwrap(), vec![resource]);
}

#[test]
fn a_large_preserved_photoshop_resource_is_written_across_several_app13_segments() {
    let preserved = big_resource(0x0305, 150_000);
    let irb = crate::iim::encode_irb(std::slice::from_ref(&preserved));
    let blocks: Vec<&[u8]> = irb.chunks(60_000).collect();
    let original = jpeg_with_photoshop_blocks(&blocks);
    let iim_block = crate::iim::encode_iim(&photorig_core::MetadataFields {
        city: Some("Göteborg".to_owned()),
        ..Default::default()
    })
    .unwrap();

    let rewritten = embed_with(&original, small_packet(), iim_block.clone()).unwrap();

    let segments = read_jpeg_segments(&mut &rewritten[..]).unwrap();
    let photoshop_segments: Vec<&JpegSegment> = segments
        .segments
        .iter()
        .filter(|segment| segment.marker == 0xed)
        .collect();
    assert!(photoshop_segments.len() >= 3);
    for segment in &photoshop_segments {
        assert!(segment.payload.starts_with(PHOTOSHOP_SIGNATURE));
        assert!(segment.payload.len() <= 65_533);
    }
    let resources = segments.photoshop_resources().unwrap();
    assert!(resources.contains(&preserved));
    assert_eq!(
        crate::iim::iptc_resources(&resources).collect::<Vec<_>>(),
        vec![iim_block.as_slice()]
    );
}

#[test]
fn small_photoshop_resources_stay_in_a_single_app13_segment() {
    let jpeg = support::camera_jpeg_without_metadata();

    let rewritten = embed_with(
        &jpeg,
        small_packet(),
        vec![0x1c, 0x02, 0x00, 0x00, 0x02, 0x00, 0x04],
    )
    .unwrap();

    let photoshop_count = segment_kinds(&rewritten)
        .iter()
        .filter(|kind| **kind == "photoshop")
        .count();
    assert_eq!(photoshop_count, 1);
}

#[test]
fn an_xmp_packet_too_large_for_one_segment_is_refused_and_nothing_is_written() {
    let jpeg = support::camera_jpeg_without_metadata();
    let mut sink = Vec::new();
    let embed = JpegMetadataEmbed {
        xmp_packet: vec![b'x'; 70_000],
        iim_block: Vec::new(),
    };

    let failure = embed_metadata(&mut &jpeg[..], &mut sink, &embed).unwrap_err();

    assert!(matches!(
        failure,
        MetaError::XmpPacketTooLargeForJpeg {
            packet_bytes: 70_000,
            ..
        }
    ));
    assert!(sink.is_empty());
}

#[test]
fn an_indented_xmp_packet_over_the_limit_is_written_without_its_whitespace() {
    let mut metadata = PhotoMetadata::default();
    metadata.fields.city = Some("Göteborg".to_owned());
    let compact = packet_for(&metadata);
    let indented = compact.replace("><", ">\n<").replace(
        "</x:xmpmeta>",
        &format!("{}</x:xmpmeta>", " ".repeat(70_000)),
    );
    assert!(indented.len() > 65_000);
    let jpeg = support::camera_jpeg_without_metadata();

    let rewritten = embed_with(&jpeg, indented.into_bytes(), Vec::new()).unwrap();

    let segments = read_jpeg_segments(&mut &rewritten[..]).unwrap();
    let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
    assert!(packet.len() <= 65_504);
    assert_eq!(
        crate::xmp::read_metadata(&crate::xmp::parse_xmp(&packet).unwrap())
            .fields
            .city
            .as_deref(),
        Some("Göteborg")
    );
}

#[test]
fn a_segment_longer_than_the_format_allows_is_never_written() {
    let oversize = JpegSegment {
        marker: 0xed,
        payload: vec![0; 65_534],
    };
    let mut sink = CountingSink::new(Vec::new());

    let failure = write_segment(&mut sink, &oversize).unwrap_err();

    assert!(matches!(
        failure,
        MetaError::JpegSegmentTooLarge {
            payload_bytes: 65_534,
            limit_bytes: 65_533,
            ..
        }
    ));
    assert!(sink.inner.is_empty());
}

#[test]
fn the_longest_allowed_segment_is_written_with_its_exact_length() {
    let longest = JpegSegment {
        marker: 0xe5,
        payload: vec![7; 65_533],
    };
    let mut sink = CountingSink::new(Vec::new());

    write_segment(&mut sink, &longest).unwrap();

    assert_eq!(&sink.inner[..4], &[0xff, 0xe5, 0xff, 0xff]);
    assert_eq!(sink.inner.len(), 65_537);
}

#[test]
fn new_metadata_goes_after_jfif_and_exif_in_a_jpeg_without_any() {
    let jpeg = support::camera_jpeg_without_metadata();

    let rewritten = embed_with(&jpeg, small_packet(), Vec::new()).unwrap();

    assert_eq!(&rewritten[..2], &[0xff, 0xd8]);
    assert_eq!(
        segment_kinds(&rewritten),
        vec!["jfif", "exif", "xmp", "photoshop", "quantization", "scan"]
    );
    assert!(rewritten.ends_with(support::SCAN_AND_IMAGE_DATA));
}

#[test]
fn new_metadata_goes_after_exif_even_when_exif_comes_before_jfif() {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe1, support::EXIF_APP1_PAYLOAD);
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    support::push_segment(&mut jpeg, 0xdb, &[1, 2, 3]);
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0xff, 0xd9]);

    let rewritten = embed_with(&jpeg, small_packet(), Vec::new()).unwrap();

    assert_eq!(
        segment_kinds(&rewritten),
        vec!["exif", "jfif", "xmp", "photoshop", "quantization", "scan"]
    );
}

#[test]
fn new_metadata_goes_first_when_the_jpeg_has_no_jfif_or_exif() {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xdb, &[1, 2, 3]);
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0xff, 0xd9]);

    let rewritten = embed_with(&jpeg, small_packet(), Vec::new()).unwrap();

    assert_eq!(
        segment_kinds(&rewritten),
        vec!["xmp", "photoshop", "quantization", "scan"]
    );
}

#[test]
fn existing_xmp_and_app13_are_replaced_where_they_already_are() {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    support::push_segment(&mut jpeg, 0xe1, support::EXIF_APP1_PAYLOAD);
    let mut xmp_payload = XMP_APP1_SIGNATURE.to_vec();
    xmp_payload.extend_from_slice(b"old packet");
    support::push_segment(&mut jpeg, 0xe1, &xmp_payload);
    support::push_segment(&mut jpeg, 0xe2, b"ICC_PROFILE\x00");
    support::push_segment(
        &mut jpeg,
        0xed,
        &support::build_app13(&[big_resource(0x0305, 8)]),
    );
    support::push_segment(&mut jpeg, 0xdb, &[1, 2, 3]);
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0xff, 0xd9]);

    let rewritten = embed_with(&jpeg, small_packet(), Vec::new()).unwrap();

    assert_eq!(
        segment_kinds(&rewritten),
        vec![
            "jfif",
            "exif",
            "xmp",
            "other",
            "photoshop",
            "quantization",
            "scan"
        ]
    );
}

#[test]
fn a_missing_app13_is_added_right_after_the_existing_xmp() {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    let mut xmp_payload = XMP_APP1_SIGNATURE.to_vec();
    xmp_payload.extend_from_slice(b"old packet");
    support::push_segment(&mut jpeg, 0xe1, &xmp_payload);
    support::push_segment(&mut jpeg, 0xe2, b"ICC_PROFILE\x00");
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0xff, 0xd9]);

    let rewritten = embed_with(&jpeg, small_packet(), Vec::new()).unwrap();

    assert_eq!(
        segment_kinds(&rewritten),
        vec!["jfif", "xmp", "photoshop", "other", "scan"]
    );
}

#[test]
fn extended_xmp_segments_stay_byte_identical_and_in_place() {
    let mut extension_payload = EXTENSION_APP1_SIGNATURE.to_vec();
    extension_payload.extend_from_slice(&[b'A'; 40]);
    extension_payload.extend_from_slice(&[0, 0, 0, 100, 0, 0, 0, 0]);
    extension_payload.extend_from_slice(b"extension chunk payload");
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    let mut xmp_payload = XMP_APP1_SIGNATURE.to_vec();
    xmp_payload.extend_from_slice(b"old packet");
    support::push_segment(&mut jpeg, 0xe1, &xmp_payload);
    support::push_segment(&mut jpeg, 0xe1, &extension_payload);
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0xff, 0xd9]);

    let rewritten = embed_with(&jpeg, small_packet(), Vec::new()).unwrap();

    assert_eq!(
        segment_kinds(&rewritten),
        vec!["jfif", "xmp", "photoshop", "extended-xmp", "scan"]
    );
    let segments = read_jpeg_segments(&mut &rewritten[..]).unwrap();
    assert!(
        segments
            .segments
            .iter()
            .any(|segment| segment.payload == extension_payload)
    );
}

const PARAMETERLESS_MARKERS: [u8; 9] = [0x01, 0xd0, 0xd1, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7];

fn with_a_parameterless_marker_after_soi(jpeg: &[u8], marker: u8) -> Vec<u8> {
    let mut stray = jpeg[..2].to_vec();
    stray.extend([0xff, marker]);
    stray.extend(&jpeg[2..]);
    stray
}

#[test]
fn parameterless_markers_in_the_header_are_skipped_when_reading() {
    let clean = support::sample_jpeg_bytes();
    let expected = read_jpeg_segments(&clean[..]).unwrap();

    for marker in PARAMETERLESS_MARKERS {
        let stray = with_a_parameterless_marker_after_soi(&clean, marker);

        assert_eq!(
            read_jpeg_segments(&stray[..]).unwrap(),
            expected,
            "{marker:#04x}"
        );
    }
}

#[test]
fn embedding_into_a_jpeg_with_parameterless_markers_in_its_header_writes_a_parsable_file_without_them()
 {
    let clean = support::sample_jpeg_bytes();
    let expected = embed_with(&clean, small_packet(), Vec::new()).unwrap();

    for marker in PARAMETERLESS_MARKERS {
        let stray = with_a_parameterless_marker_after_soi(&clean, marker);

        let written = embed_with(&stray, small_packet(), Vec::new()).unwrap();

        assert_eq!(written, expected, "{marker:#04x}");
        assert!(read_jpeg_segments(&written[..]).is_ok());
    }
}
