use super::tests_support as support;
use super::*;
use crate::icc::tests_support::profile_described_as;
use crate::xmp::{PhotoMetadata, packet_for};

const SOME_TIFF: &[u8] = b"II*\x00\x08\x00\x00\x00\x00\x00\x00\x00\x00\x00";

fn embed() -> JpegMetadataEmbed {
    JpegMetadataEmbed {
        xmp_packet: packet_for(&PhotoMetadata::default()).into_bytes(),
        iim_block: vec![0x1c, 0x02, 0x00, 0x00, 0x02, 0x00, 0x04],
    }
}

fn embedded(jpeg: &[u8], camera_parts: &JpegCameraEmbed) -> Result<Vec<u8>> {
    let mut sink = Vec::new();
    embed_metadata_with_camera_parts(&mut &jpeg[..], &mut sink, &embed(), camera_parts)?;
    Ok(sink)
}

fn parts(exif_tiff: &[u8], profile: &[u8]) -> JpegCameraEmbed {
    JpegCameraEmbed {
        exif_tiff: Some(exif_tiff.to_vec()),
        icc_profile: Some(profile.to_vec()),
    }
}

fn kinds(jpeg: &[u8]) -> Vec<&'static str> {
    read_jpeg_segments(&mut &jpeg[..])
        .unwrap()
        .segments
        .iter()
        .map(|segment| match segment.marker {
            0xe0 => "jfif",
            0xe1 if is_exif_app1(segment) => "exif",
            0xe1 if is_xmp_app1(segment) => "xmp",
            0xe2 if is_icc_app2(segment) => "icc",
            0xed => "photoshop",
            0xdb => "quantization",
            0xda => "scan",
            _ => "other",
        })
        .collect()
}

fn encoder_output() -> Vec<u8> {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    support::push_segment(&mut jpeg, 0xdb, &[1, 2, 3, 4, 5]);
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(support::SCAN_AND_IMAGE_DATA);
    jpeg
}

fn camera_jpeg_with_exif_and_profile(profile: &[u8]) -> Vec<u8> {
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    support::push_segment(&mut jpeg, 0xe1, support::EXIF_APP1_PAYLOAD);
    for segment in icc_app2_segments(profile).unwrap() {
        support::push_segment(&mut jpeg, segment.marker, &segment.payload);
    }
    support::push_segment(&mut jpeg, 0xdb, &[1, 2, 3, 4, 5]);
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(support::SCAN_AND_IMAGE_DATA);
    jpeg
}

#[test]
fn a_rendered_jpeg_gets_exif_then_icc_then_xmp_then_photoshop_after_jfif() {
    let profile = profile_described_as("Adobe RGB (1998)", false);

    let jpeg = embedded(&encoder_output(), &parts(SOME_TIFF, &profile)).unwrap();

    assert_eq!(
        kinds(&jpeg),
        [
            "jfif",
            "exif",
            "icc",
            "xmp",
            "photoshop",
            "quantization",
            "scan"
        ]
    );
}

#[test]
fn the_exif_block_is_the_given_tiff_after_the_exif_signature() {
    let jpeg = embedded(&encoder_output(), &parts(SOME_TIFF, &[])).unwrap();

    let segments = read_jpeg_segments(&mut &jpeg[..]).unwrap();

    assert_eq!(segments.exif_tiff(), Some(SOME_TIFF));
}

#[test]
fn the_profile_is_copied_byte_for_byte() {
    let profile = profile_described_as("Adobe RGB (1998)", false);

    let jpeg = embedded(&encoder_output(), &parts(SOME_TIFF, &profile)).unwrap();

    let segments = read_jpeg_segments(&mut &jpeg[..]).unwrap();
    assert_eq!(segments.icc_profile(), Some(profile));
}

#[test]
fn a_profile_over_one_segment_survives_as_a_chunk_sequence() {
    let mut profile = profile_described_as("Adobe RGB (1998)", false);
    profile.resize(150_000, 7);

    let jpeg = embedded(&encoder_output(), &parts(SOME_TIFF, &profile)).unwrap();

    let segments = read_jpeg_segments(&mut &jpeg[..]).unwrap();
    let numbering: Vec<(u8, u8)> = segments
        .segments
        .iter()
        .filter(|segment| is_icc_app2(segment))
        .map(|segment| (segment.payload[12], segment.payload[13]))
        .collect();
    assert_eq!(numbering, [(1, 3), (2, 3), (3, 3)]);
    assert_eq!(segments.icc_profile(), Some(profile));
}

#[test]
fn a_photo_without_a_profile_gets_no_profile_segments() {
    let camera_parts = JpegCameraEmbed {
        exif_tiff: Some(SOME_TIFF.to_vec()),
        icc_profile: None,
    };

    let jpeg = embedded(&encoder_output(), &camera_parts).unwrap();

    assert_eq!(
        kinds(&jpeg),
        ["jfif", "exif", "xmp", "photoshop", "quantization", "scan"]
    );
}

#[test]
fn new_exif_and_profile_replace_the_old_ones_where_they_stood() {
    let old_profile = profile_described_as("Display P3", true);
    let new_profile = profile_described_as("sRGB IEC61966-2.1", false);

    let jpeg = embedded(
        &camera_jpeg_with_exif_and_profile(&old_profile),
        &parts(SOME_TIFF, &new_profile),
    )
    .unwrap();

    assert_eq!(
        kinds(&jpeg),
        [
            "jfif",
            "exif",
            "icc",
            "xmp",
            "photoshop",
            "quantization",
            "scan"
        ]
    );
    let segments = read_jpeg_segments(&mut &jpeg[..]).unwrap();
    assert_eq!(segments.exif_tiff(), Some(SOME_TIFF));
    assert_eq!(segments.icc_profile(), Some(new_profile));
}

#[test]
fn writing_only_xmp_and_iptc_leaves_the_exif_and_profile_untouched() {
    let profile = profile_described_as("Adobe RGB (1998)", false);
    let camera_jpeg = camera_jpeg_with_exif_and_profile(&profile);
    let mut sink = Vec::new();

    embed_metadata(&mut &camera_jpeg[..], &mut sink, &embed()).unwrap();

    assert_eq!(
        kinds(&sink),
        [
            "jfif",
            "exif",
            "icc",
            "xmp",
            "photoshop",
            "quantization",
            "scan"
        ]
    );
    let segments = read_jpeg_segments(&mut &sink[..]).unwrap();
    assert_eq!(segments.exif_tiff(), Some(&support::EXIF_APP1_PAYLOAD[6..]));
    assert_eq!(segments.icc_profile(), Some(profile));
}

#[test]
fn the_image_data_after_the_header_is_copied_unchanged() {
    let jpeg = embedded(&encoder_output(), &parts(SOME_TIFF, &[1, 2, 3])).unwrap();

    assert!(jpeg.ends_with(support::SCAN_AND_IMAGE_DATA));
}

#[test]
fn an_exif_block_too_large_for_one_segment_is_refused() {
    let camera_parts = JpegCameraEmbed {
        exif_tiff: Some(vec![0; 70_000]),
        icc_profile: None,
    };

    let failure = embedded(&encoder_output(), &camera_parts).unwrap_err();

    assert!(matches!(
        failure,
        MetaError::JpegSegmentTooLarge { marker: 0xe1, .. }
    ));
}
