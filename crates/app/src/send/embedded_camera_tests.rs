use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use photorig_core::{CameraInfo, GpsFix, MetadataFields, Orientation, ShootingData};
use photorig_meta::{
    ExifByteOrder, ExifColorSpace, ExifFacts, JpegCameraEmbed, JpegMetadataEmbed, PhotoMetadata,
    adobe_rgb_1998_compatible_profile, embed_metadata_with_camera_parts, encode_exif_tiff,
    packet_for, read_jpeg_segments, srgb_compatible_profile,
};
use photorig_preview::{CameraColorSpace, RawFile, RawInfo, RgbaImage, decode_jpeg, encode_jpeg};

use super::error::SendError;
use super::render::{RenderSpec, render_jpeg};

const EXIF_IFD_TAG: u16 = 0x8769;
const COLOR_SPACE_TAG: u16 = 0xA001;
const JPEG_OFFSET_TAG: u16 = 0x0201;
const JPEG_LENGTH_TAG: u16 = 0x0202;
const LONG_TYPE: u16 = 4;

fn gradient(width: u32, height: u32) -> RgbaImage {
    let mut pixels = Vec::new();
    for row in 0..height {
        for column in 0..width {
            pixels.extend_from_slice(&[
                (column * 255 / width) as u8,
                (row * 255 / height) as u8,
                ((column + row) % 256) as u8,
                255,
            ]);
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

pub(crate) fn capture_time() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 10, 3)
        .and_then(|day| day.and_hms_milli_opt(18, 13, 16, 310))
        .unwrap()
}

fn stockholm() -> GpsFix {
    GpsFix {
        latitude_degrees: 59.329_323,
        longitude_degrees: 18.068_581,
        altitude_metres: Some(28.0),
        utc_date: NaiveDate::from_ymd_opt(2026, 10, 3),
        utc_time: NaiveTime::from_hms_opt(16, 13, 15),
    }
}

pub(crate) fn camera_facts(gps: Option<GpsFix>) -> ExifFacts {
    ExifFacts {
        camera_make: Some("NIKON CORPORATION".to_owned()),
        camera: CameraInfo {
            model: Some("NIKON Z 6".to_owned()),
            serial: Some("6001234".to_owned()),
        },
        software: Some("Ver.03.40".to_owned()),
        capture_time: Some(capture_time()),
        capture_offset: Some("+02:00".to_owned()),
        shooting: ShootingData {
            shutter_seconds: Some(1.0 / 250.0),
            f_number: Some(2.8),
            iso: Some(1600),
            exposure_compensation_stops: Some(-0.5),
            focal_length_millimetres: Some(70.0),
            lens: Some("NIKKOR Z 24-70mm f/2.8 S".to_owned()),
        },
        pixel_size: (640, 480),
        color_space: ExifColorSpace::Srgb,
        gps,
    }
}

pub(crate) fn adobe_rgb_profile() -> Vec<u8> {
    adobe_rgb_1998_compatible_profile()
}

fn profile_padded_to(mut profile: Vec<u8>, total_bytes: usize) -> Vec<u8> {
    profile.resize(total_bytes, 0x5A);
    profile[..4].copy_from_slice(&(total_bytes as u32).to_be_bytes());
    profile
}

fn jpeg_with_camera_parts(
    facts: &ExifFacts,
    profile: Option<&[u8]>,
    picture: &RgbaImage,
) -> Vec<u8> {
    let encoded = encode_jpeg(picture, 95).unwrap();
    let tiff = encode_exif_tiff(facts, ExifByteOrder::LittleEndian);
    let embed = JpegMetadataEmbed {
        xmp_packet: packet_for(&PhotoMetadata::default()).into_bytes(),
        iim_block: Vec::new(),
    };
    let camera_parts = JpegCameraEmbed {
        exif_tiff: Some(&tiff),
        icc_profile: profile,
    };
    let mut jpeg = Vec::new();
    embed_metadata_with_camera_parts(&mut &encoded[..], &mut jpeg, &embed, &camera_parts).unwrap();
    jpeg
}

pub(crate) fn jpeg_from_a_camera_with_an_adobe_rgb_profile() -> Vec<u8> {
    jpeg_with_camera_parts(
        &camera_facts(None),
        Some(&adobe_rgb_profile()),
        &gradient(640, 480),
    )
}

fn write_source(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let source = folder.join(name);
    std::fs::write(&source, bytes).unwrap();
    source
}

fn spec() -> RenderSpec {
    RenderSpec {
        quality: 90,
        size_limit_bytes: None,
        crop: None,
        long_edge: None,
        convert_to_srgb: false,
        watermark: None,
        orientation: Orientation::Normal,
    }
}

fn rendered(source: &Path, spec: &RenderSpec) -> Vec<u8> {
    render_jpeg(source, spec, &PhotoMetadata::default()).unwrap()
}

pub(crate) fn exif_of(jpeg: &[u8]) -> RawInfo {
    let segments = read_jpeg_segments(jpeg).unwrap();
    RawInfo::from_bytes(segments.exif_tiff().expect("the JPEG has an Exif block")).unwrap()
}

pub(crate) fn profile_of(jpeg: &[u8]) -> Option<Vec<u8>> {
    read_jpeg_segments(jpeg).unwrap().icc_profile()
}

fn decoded_size(jpeg: &[u8]) -> (u32, u32) {
    let image = decode_jpeg(jpeg, None).unwrap();
    (image.width, image.height)
}

fn tag_value(tiff: &[u8], ifd_start: usize, wanted: u16) -> Option<u32> {
    let count = u16::from_le_bytes([tiff[ifd_start], tiff[ifd_start + 1]]) as usize;
    (0..count)
        .map(|index| ifd_start + 2 + index * 12)
        .find(|entry| u16::from_le_bytes([tiff[*entry], tiff[*entry + 1]]) == wanted)
        .map(|entry| u32::from_le_bytes(tiff[entry + 8..entry + 12].try_into().unwrap()))
}

fn color_space_of(jpeg: &[u8]) -> u32 {
    let segments = read_jpeg_segments(jpeg).unwrap();
    let tiff = segments.exif_tiff().unwrap();
    let first_ifd = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let exif_ifd = tag_value(tiff, first_ifd, EXIF_IFD_TAG).unwrap() as usize;
    tag_value(tiff, exif_ifd, COLOR_SPACE_TAG).unwrap()
}

fn assert_close(actual: Option<f64>, expected: Option<f64>) {
    match (actual, expected) {
        (Some(actual), Some(expected)) => assert!(
            (actual - expected).abs() <= expected.abs() * 1e-6,
            "{actual} is not {expected}"
        ),
        (actual, expected) => assert_eq!(actual, expected),
    }
}

#[test]
fn a_jpeg_rendered_from_a_jpeg_carries_the_camera_facts_of_its_source() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_camera_parts(&camera_facts(None), None, &gradient(640, 480));
    let source = write_source(folder.path(), "source.jpg", &bytes);

    let jpeg = rendered(
        &source,
        &RenderSpec {
            long_edge: Some(320),
            ..spec()
        },
    );

    let written = exif_of(&jpeg);
    assert_eq!(written.camera_make.as_deref(), Some("NIKON CORPORATION"));
    assert_eq!(written.camera.model.as_deref(), Some("NIKON Z 6"));
    assert_eq!(written.camera.serial.as_deref(), Some("6001234"));
    assert_eq!(written.capture_time, Some(capture_time()));
    assert_eq!(written.capture_offset.as_deref(), Some("+02:00"));
    assert_eq!(
        written.shooting.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/2.8 S")
    );
    assert_eq!(written.shooting.shutter_text().as_deref(), Some("1/250"));
    assert_eq!(written.shooting.f_number, Some(2.8));
    assert_eq!(written.shooting.iso, Some(1600));
    assert_eq!(written.shooting.exposure_compensation_stops, Some(-0.5));
    assert_eq!(written.shooting.focal_length_millimetres, Some(70.0));
    assert_eq!(written.orientation, Orientation::Normal);
}

#[test]
fn the_written_pixel_dimensions_match_the_output_after_a_resize_and_a_rotation() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_camera_parts(&camera_facts(None), None, &gradient(640, 480));
    let source = write_source(folder.path(), "source.jpg", &bytes);

    let jpeg = rendered(
        &source,
        &RenderSpec {
            long_edge: Some(320),
            orientation: Orientation::Rotate90,
            ..spec()
        },
    );

    assert_eq!(decoded_size(&jpeg), (240, 320));
    assert_eq!(exif_of(&jpeg).pixel_size, Some((240, 320)));
}

#[test]
fn the_software_names_photorig_and_its_version() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_camera_parts(&camera_facts(None), None, &gradient(64, 48));
    let source = write_source(folder.path(), "source.jpg", &bytes);

    let jpeg = rendered(&source, &spec());

    let segments = read_jpeg_segments(&jpeg[..]).unwrap();
    let tiff = segments.exif_tiff().unwrap();
    let software = format!("PhotoRig {}", crate::build_info::VERSION);
    assert!(
        tiff.windows(software.len())
            .any(|window| window == software.as_bytes())
    );
}

#[test]
fn a_source_without_exif_still_gets_an_upright_orientation_and_its_size() {
    let folder = tempfile::tempdir().unwrap();
    let bare = encode_jpeg(&gradient(100, 50), 90).unwrap();
    let source = write_source(folder.path(), "bare.jpg", &bare);

    let jpeg = rendered(&source, &spec());

    let written = exif_of(&jpeg);
    assert_eq!(written.orientation, Orientation::Normal);
    assert_eq!(written.pixel_size, Some((100, 50)));
    assert_eq!(written.capture_time, None);
    assert_eq!(written.camera.model, None);
}

fn raw_with_preview(facts: &ExifFacts, preview_jpeg: &[u8]) -> Vec<u8> {
    raw_with_previews(facts, &[preview_jpeg])
}

pub(crate) fn raw_with_previews(facts: &ExifFacts, preview_jpegs: &[&[u8]]) -> Vec<u8> {
    let mut tiff = encode_exif_tiff(facts, ExifByteOrder::LittleEndian);
    let entry_count = u16::from_le_bytes([tiff[8], tiff[9]]) as usize;
    let mut next_ifd_pointer = 8 + 2 + entry_count * 12;
    for preview_jpeg in preview_jpegs {
        next_ifd_pointer = append_preview_ifd(&mut tiff, next_ifd_pointer, preview_jpeg);
    }
    tiff
}

fn append_preview_ifd(tiff: &mut Vec<u8>, ifd_pointer: usize, preview_jpeg: &[u8]) -> usize {
    let thumbnail_ifd = tiff.len() as u32;
    tiff[ifd_pointer..ifd_pointer + 4].copy_from_slice(&thumbnail_ifd.to_le_bytes());
    let jpeg_start = thumbnail_ifd + 2 + 2 * 12 + 4;
    tiff.extend(2u16.to_le_bytes());
    for (tag, value) in [
        (JPEG_OFFSET_TAG, jpeg_start),
        (JPEG_LENGTH_TAG, preview_jpeg.len() as u32),
    ] {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(LONG_TYPE.to_le_bytes());
        tiff.extend(1u32.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    let next_ifd_pointer = tiff.len();
    tiff.extend(0u32.to_le_bytes());
    tiff.extend(preview_jpeg);
    next_ifd_pointer
}

fn synthetic_raw(folder: &Path, gps: Option<GpsFix>, profile: Option<&[u8]>) -> PathBuf {
    let preview = jpeg_without_exif(profile, &gradient(480, 320));
    let facts = ExifFacts {
        pixel_size: (6048, 4024),
        ..camera_facts(gps)
    };
    write_source(folder, "synthetic.nef", &raw_with_preview(&facts, &preview))
}

fn jpeg_without_exif(profile: Option<&[u8]>, picture: &RgbaImage) -> Vec<u8> {
    let encoded = encode_jpeg(picture, 90).unwrap();
    let embed = JpegMetadataEmbed {
        xmp_packet: packet_for(&PhotoMetadata::default()).into_bytes(),
        iim_block: Vec::new(),
    };
    let camera_parts = JpegCameraEmbed {
        exif_tiff: None,
        icc_profile: profile,
    };
    let mut jpeg = Vec::new();
    embed_metadata_with_camera_parts(&mut &encoded[..], &mut jpeg, &embed, &camera_parts).unwrap();
    jpeg
}

#[test]
fn a_jpeg_rendered_from_a_raw_carries_the_camera_facts_of_the_raw() {
    let folder = tempfile::tempdir().unwrap();
    let source = synthetic_raw(folder.path(), None, None);

    let jpeg = rendered(&source, &spec());

    let written = exif_of(&jpeg);
    assert_eq!(written.camera_make.as_deref(), Some("NIKON CORPORATION"));
    assert_eq!(written.camera.model.as_deref(), Some("NIKON Z 6"));
    assert_eq!(written.capture_time, Some(capture_time()));
    assert_eq!(written.shooting.iso, Some(1600));
    assert_eq!(written.shooting.f_number, Some(2.8));
    assert_eq!(
        written.shooting.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/2.8 S")
    );
    assert_eq!(written.orientation, Orientation::Normal);
    assert_eq!(written.pixel_size, Some(decoded_size(&jpeg)));
    assert_eq!(decoded_size(&jpeg), (480, 320));
}

fn first_sample_nef() -> Option<PathBuf> {
    let samples = PathBuf::from(std::env::var_os("PHOTORIG_SAMPLES")?);
    let mut nefs: Vec<PathBuf> = std::fs::read_dir(samples)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("nef"))
        })
        .collect();
    nefs.sort();
    nefs.into_iter().next()
}

#[test]
fn a_jpeg_rendered_from_a_real_nef_carries_what_the_camera_recorded() {
    let Some(sample) = first_sample_nef() else {
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let nef = folder.path().join("copy.NEF");
    std::fs::copy(&sample, &nef).unwrap();
    let recorded = RawFile::open(&nef).unwrap().info;

    let jpeg = rendered(
        &nef,
        &RenderSpec {
            long_edge: Some(800),
            ..spec()
        },
    );

    let written = exif_of(&jpeg);
    assert_eq!(written.camera_make, recorded.camera_make);
    assert_eq!(written.camera.model, recorded.camera.model);
    assert_eq!(written.camera.serial, recorded.camera.serial);
    assert_eq!(written.capture_time, recorded.capture_time);
    assert_eq!(written.shooting.lens, recorded.shooting.lens);
    assert_eq!(written.shooting.iso, recorded.shooting.iso);
    assert_close(written.shooting.f_number, recorded.shooting.f_number);
    assert_close(
        written.shooting.shutter_seconds,
        recorded.shooting.shutter_seconds,
    );
    assert_close(
        written.shooting.focal_length_millimetres,
        recorded.shooting.focal_length_millimetres,
    );
    assert!(recorded.shooting.lens.is_some() && recorded.shooting.iso.is_some());
    assert_eq!(written.orientation, Orientation::Normal);
    assert_eq!(written.pixel_size, Some(decoded_size(&jpeg)));
}

#[test]
fn an_adobe_rgb_profile_is_copied_into_the_rendered_jpeg_unchanged() {
    let folder = tempfile::tempdir().unwrap();
    let profile = adobe_rgb_profile();
    let bytes = jpeg_with_camera_parts(&camera_facts(None), Some(&profile), &gradient(640, 480));
    let source = write_source(folder.path(), "adobe.jpg", &bytes);

    let jpeg = rendered(
        &source,
        &RenderSpec {
            long_edge: Some(320),
            ..spec()
        },
    );

    assert_eq!(profile_of(&jpeg), Some(profile));
}

#[test]
fn a_profile_in_several_chunks_comes_out_as_a_correct_chunk_sequence() {
    let folder = tempfile::tempdir().unwrap();
    let profile = profile_padded_to(adobe_rgb_profile(), 140_000);
    let bytes = jpeg_with_camera_parts(&camera_facts(None), Some(&profile), &gradient(64, 48));
    let source = write_source(folder.path(), "big-profile.jpg", &bytes);

    let jpeg = rendered(&source, &spec());

    let segments = read_jpeg_segments(&jpeg[..]).unwrap();
    let numbering: Vec<(u8, u8)> = segments
        .segments
        .iter()
        .filter(|segment| segment.marker == 0xe2)
        .map(|segment| (segment.payload[12], segment.payload[13]))
        .collect();
    assert_eq!(numbering, [(1, 3), (2, 3), (3, 3)]);
    assert_eq!(segments.icc_profile(), Some(profile));
}

#[test]
fn a_raw_whose_preview_has_a_profile_passes_it_on() {
    let folder = tempfile::tempdir().unwrap();
    let profile = adobe_rgb_profile();
    let source = synthetic_raw(folder.path(), None, Some(&profile));

    let jpeg = rendered(&source, &spec());

    assert_eq!(profile_of(&jpeg), Some(profile));
}

#[test]
fn a_source_without_a_profile_produces_none() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_camera_parts(&camera_facts(None), None, &gradient(64, 48));
    let source = write_source(folder.path(), "plain.jpg", &bytes);
    let raw = synthetic_raw(folder.path(), None, None);

    assert_eq!(profile_of(&rendered(&source, &spec())), None);
    assert_eq!(profile_of(&rendered(&raw, &spec())), None);
}

#[test]
fn the_color_space_is_srgb_without_a_profile_or_with_an_srgb_one_and_uncalibrated_otherwise() {
    let folder = tempfile::tempdir().unwrap();
    let render_with_profile = |name: &str, profile: Option<Vec<u8>>| {
        let bytes =
            jpeg_with_camera_parts(&camera_facts(None), profile.as_deref(), &gradient(64, 48));
        rendered(&write_source(folder.path(), name, &bytes), &spec())
    };

    let without = render_with_profile("none.jpg", None);
    let srgb = render_with_profile("srgb.jpg", Some(srgb_compatible_profile()));
    let adobe = render_with_profile("adobe.jpg", Some(adobe_rgb_profile()));

    assert_eq!(color_space_of(&without), 1);
    assert_eq!(color_space_of(&srgb), 1);
    assert_eq!(color_space_of(&adobe), 0xFFFF);
}

#[test]
fn gps_survives_a_render_when_the_source_has_it() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_camera_parts(&camera_facts(Some(stockholm())), None, &gradient(64, 48));
    let jpeg_source = write_source(folder.path(), "located.jpg", &bytes);
    let raw_source = synthetic_raw(folder.path(), Some(stockholm()), None);

    for source in [jpeg_source, raw_source] {
        let fix = exif_of(&rendered(&source, &spec())).gps.unwrap();

        assert!((fix.latitude_degrees - 59.329_323).abs() < 1e-6);
        assert!((fix.longitude_degrees - 18.068_581).abs() < 1e-6);
        assert_eq!(fix.altitude_metres, Some(28.0));
        assert_eq!(fix.utc_date, NaiveDate::from_ymd_opt(2026, 10, 3));
        assert_eq!(fix.utc_time, NaiveTime::from_hms_opt(16, 13, 15));
    }
}

#[test]
fn no_gps_is_written_when_the_source_has_none() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_camera_parts(&camera_facts(None), None, &gradient(64, 48));
    let jpeg_source = write_source(folder.path(), "unlocated.jpg", &bytes);
    let raw_source = synthetic_raw(folder.path(), None, None);

    for source in [jpeg_source, raw_source] {
        assert_eq!(exif_of(&rendered(&source, &spec())).gps, None);
    }
}

#[test]
fn the_size_limit_counts_the_profile_that_gets_embedded() {
    let folder = tempfile::tempdir().unwrap();
    let profile = profile_padded_to(adobe_rgb_profile(), 20_000);
    let bytes = jpeg_with_camera_parts(&camera_facts(None), Some(&profile), &gradient(640, 480));
    let source = write_source(folder.path(), "profiled.jpg", &bytes);
    let unlimited = rendered(&source, &spec());
    let limit = unlimited.len() as u64 * 6 / 10;

    let limited = rendered(
        &source,
        &RenderSpec {
            size_limit_bytes: Some(limit),
            ..spec()
        },
    );

    assert!(limited.len() as u64 <= limit);
    assert_eq!(profile_of(&limited), Some(profile));
    assert_eq!(decoded_size(&limited), (640, 480));
}

fn exif_segment_length(jpeg: &[u8]) -> usize {
    let segments = read_jpeg_segments(jpeg).unwrap();
    let exif_segment = segments
        .segments
        .iter()
        .find(|segment| segment.payload.starts_with(b"Exif\0\0"))
        .expect("the JPEG has an Exif block");
    exif_segment.payload.len() + 4
}

#[test]
fn the_size_limit_counts_the_exif_block_too() {
    let folder = tempfile::tempdir().unwrap();
    let bare = encode_jpeg(&gradient(640, 480), 90).unwrap();
    let source = write_source(folder.path(), "bare.jpg", &bare);
    let unlimited = rendered(&source, &spec());
    let fits_only_without_exif =
        unlimited.len() as u64 - exif_segment_length(&unlimited) as u64 / 2;

    let limited = rendered(
        &source,
        &RenderSpec {
            size_limit_bytes: Some(fits_only_without_exif),
            ..spec()
        },
    );

    assert!(limited.len() as u64 <= fits_only_without_exif);
    assert!(exif_of(&limited).pixel_size.is_some());
}

#[test]
fn an_unparseable_date_is_left_out_of_iptc_instead_of_failing_the_render() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_camera_parts(&camera_facts(None), None, &gradient(64, 48));
    let source = write_source(folder.path(), "source.jpg", &bytes);
    for bad_date in ["2026", "2026-10", "last tuesday"] {
        let metadata = PhotoMetadata {
            fields: MetadataFields {
                city: Some("Göteborg".to_owned()),
                date_created: Some(bad_date.to_owned()),
                ..MetadataFields::default()
            },
            ..PhotoMetadata::default()
        };

        let rendered = render_jpeg(&source, &spec(), &metadata).unwrap();

        let segments = read_jpeg_segments(&rendered[..]).unwrap();
        let resources = segments.photoshop_resources().unwrap();
        let mut iim = Vec::new();
        for block in photorig_meta::iptc_resources(&resources) {
            iim.extend_from_slice(block);
        }
        let decoded = photorig_meta::decode_iim(&iim).unwrap();
        assert_eq!(decoded.city.as_deref(), Some("Göteborg"), "{bad_date:?}");
        assert_eq!(decoded.date_created, None, "{bad_date:?}");
        let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
        assert!(packet.contains(bad_date), "{bad_date:?}");
    }
}

fn camera_facts_in(color_space: ExifColorSpace) -> ExifFacts {
    ExifFacts {
        color_space,
        ..camera_facts(None)
    }
}

fn rendered_jpeg_source_in(
    color_space: ExifColorSpace,
    profile: Option<&[u8]>,
    folder: &Path,
) -> Vec<u8> {
    let bytes = jpeg_with_camera_parts(&camera_facts_in(color_space), profile, &gradient(64, 48));
    rendered(&write_source(folder, "source.jpg", &bytes), &spec())
}

#[test]
fn an_adobe_rgb_jpeg_without_a_profile_gets_a_generated_adobe_rgb_profile_and_the_r03_marker() {
    let folder = tempfile::tempdir().unwrap();

    let jpeg = rendered_jpeg_source_in(ExifColorSpace::AdobeRgb, None, folder.path());

    assert_eq!(profile_of(&jpeg), Some(adobe_rgb_1998_compatible_profile()));
    assert_eq!(color_space_of(&jpeg), 0xFFFF);
    assert_eq!(exif_of(&jpeg).color_space, Some(CameraColorSpace::AdobeRgb));
}

#[test]
fn an_adobe_rgb_raw_without_a_profile_gets_the_same() {
    let folder = tempfile::tempdir().unwrap();
    let facts = ExifFacts {
        pixel_size: (6048, 4024),
        ..camera_facts_in(ExifColorSpace::AdobeRgb)
    };
    let preview = jpeg_without_exif(None, &gradient(480, 320));
    let source = write_source(
        folder.path(),
        "adobe.nef",
        &raw_with_preview(&facts, &preview),
    );

    let jpeg = rendered(&source, &spec());

    assert_eq!(profile_of(&jpeg), Some(adobe_rgb_1998_compatible_profile()));
    assert_eq!(color_space_of(&jpeg), 0xFFFF);
    assert_eq!(exif_of(&jpeg).color_space, Some(CameraColorSpace::AdobeRgb));
}

#[test]
fn an_srgb_source_without_a_profile_stays_untagged_and_srgb() {
    let folder = tempfile::tempdir().unwrap();

    let jpeg = rendered_jpeg_source_in(ExifColorSpace::Srgb, None, folder.path());

    assert_eq!(profile_of(&jpeg), None);
    assert_eq!(color_space_of(&jpeg), 1);
    assert_eq!(exif_of(&jpeg).color_space, Some(CameraColorSpace::Srgb));
}

#[test]
fn an_uncalibrated_source_without_a_profile_or_marker_stays_uncalibrated_and_untagged() {
    let folder = tempfile::tempdir().unwrap();

    let jpeg = rendered_jpeg_source_in(ExifColorSpace::Uncalibrated, None, folder.path());

    assert_eq!(profile_of(&jpeg), None);
    assert_eq!(color_space_of(&jpeg), 0xFFFF);
    assert_eq!(
        exif_of(&jpeg).color_space,
        Some(CameraColorSpace::Uncalibrated)
    );
}

#[test]
fn a_profile_the_source_carries_wins_over_the_adobe_rgb_marker() {
    let folder = tempfile::tempdir().unwrap();
    let own_profile = srgb_compatible_profile();

    let jpeg = rendered_jpeg_source_in(ExifColorSpace::AdobeRgb, Some(&own_profile), folder.path());

    assert_eq!(profile_of(&jpeg), Some(own_profile));
    assert_eq!(color_space_of(&jpeg), 1);
}

#[test]
fn a_real_nef_gets_the_profile_of_the_color_space_it_was_shot_in() {
    let Some(sample) = first_sample_nef() else {
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let nef = folder.path().join("copy.NEF");
    std::fs::copy(&sample, &nef).unwrap();
    let shot_in = RawFile::open(&nef).unwrap().info.color_space;

    let jpeg = rendered(&nef, &spec());

    match shot_in {
        Some(CameraColorSpace::AdobeRgb) => {
            assert_eq!(profile_of(&jpeg), Some(adobe_rgb_1998_compatible_profile()));
            assert_eq!(color_space_of(&jpeg), 0xFFFF);
        }
        _ => assert_eq!(profile_of(&jpeg), None),
    }
}

fn with_a_stray_marker_after_soi(jpeg: &[u8], marker: u8) -> Vec<u8> {
    let mut damaged = jpeg[..2].to_vec();
    damaged.extend([0xff, marker]);
    damaged.extend(&jpeg[2..]);
    damaged
}

fn jpeg_with_an_unreadable_exif_block() -> Vec<u8> {
    let valid = encode_jpeg(&gradient(64, 48), 90).unwrap();
    let garbage = b"Exif\0\0this is not a TIFF header";
    let mut damaged = valid[..2].to_vec();
    damaged.extend([0xff, 0xe1]);
    damaged.extend((garbage.len() as u16 + 2).to_be_bytes());
    damaged.extend(garbage);
    damaged.extend(&valid[2..]);
    damaged
}

#[test]
fn a_source_with_stray_parameterless_markers_in_its_header_renders_with_its_exif_and_profile() {
    let folder = tempfile::tempdir().unwrap();
    let profile = adobe_rgb_profile();
    let clean = jpeg_with_camera_parts(&camera_facts(None), Some(&profile), &gradient(64, 48));
    for marker in [0x01, 0xd0, 0xd7] {
        let bytes = with_a_stray_marker_after_soi(&clean, marker);
        assert!(decode_jpeg(&bytes, None).is_ok());
        let source = write_source(folder.path(), "stray.jpg", &bytes);

        let jpeg = rendered(&source, &spec());

        assert_eq!(exif_of(&jpeg).camera.model.as_deref(), Some("NIKON Z 6"));
        assert_eq!(profile_of(&jpeg), Some(profile.clone()));
    }
}

#[test]
fn a_source_with_an_unreadable_exif_block_fails_the_render() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = jpeg_with_an_unreadable_exif_block();
    assert!(decode_jpeg(&bytes, None).is_ok());
    let source = write_source(folder.path(), "garbled.jpg", &bytes);

    let failure = render_jpeg(&source, &spec(), &PhotoMetadata::default()).unwrap_err();

    assert!(
        matches!(&failure, SendError::MetadataUnusable { message, .. } if message.contains("EXIF")),
        "{failure}"
    );
}
