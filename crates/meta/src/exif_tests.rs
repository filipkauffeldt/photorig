use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use photorig_core::{CameraInfo, GpsFix, Orientation, ShootingData};
use photorig_preview::RawInfo;

use super::*;
use crate::exif::{closest_ratio, degrees_minutes_seconds, signed_ratio, unsigned_ratio};

fn capture_time() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 10, 3)
        .and_then(|day| day.and_hms_milli_opt(18, 13, 16, 310))
        .unwrap()
}

fn full_facts() -> ExifFacts {
    ExifFacts {
        camera_make: Some("NIKON CORPORATION".to_owned()),
        camera: CameraInfo {
            model: Some("NIKON Z 6".to_owned()),
            serial: Some("6001234".to_owned()),
        },
        software: Some("PhotoRig 1.2.3".to_owned()),
        capture_time: Some(capture_time()),
        capture_offset: Some("+02:00".to_owned()),
        shooting: ShootingData {
            shutter_seconds: Some(1.0 / 250.0),
            f_number: Some(2.8),
            iso: Some(1600),
            exposure_compensation_stops: Some(-2.0 / 3.0),
            focal_length_millimetres: Some(70.0),
            lens: Some("NIKKOR Z 24-70mm f/2.8 S".to_owned()),
        },
        pixel_size: (1920, 1280),
        color_space: ExifColorSpace::Srgb,
        gps: Some(stockholm()),
    }
}

fn stockholm() -> GpsFix {
    GpsFix {
        latitude_degrees: 59.329_323,
        longitude_degrees: -18.068_581,
        altitude_metres: Some(-12.5),
        utc_date: NaiveDate::from_ymd_opt(2026, 10, 3),
        utc_time: NaiveTime::from_hms_milli_opt(16, 13, 15, 500),
    }
}

fn bare_facts() -> ExifFacts {
    ExifFacts {
        camera_make: None,
        camera: CameraInfo::default(),
        software: None,
        capture_time: None,
        capture_offset: None,
        shooting: ShootingData::default(),
        pixel_size: (640, 480),
        color_space: ExifColorSpace::Srgb,
        gps: None,
    }
}

fn read_back(facts: &ExifFacts, byte_order: ExifByteOrder) -> RawInfo {
    RawInfo::from_bytes(&encode_exif_tiff(facts, byte_order)).unwrap()
}

const BOTH_BYTE_ORDERS: [ExifByteOrder; 2] =
    [ExifByteOrder::LittleEndian, ExifByteOrder::BigEndian];

#[test]
fn the_camera_and_the_capture_time_read_back_in_either_byte_order() {
    for byte_order in BOTH_BYTE_ORDERS {
        let info = read_back(&full_facts(), byte_order);

        assert_eq!(info.camera_make.as_deref(), Some("NIKON CORPORATION"));
        assert_eq!(info.camera.model.as_deref(), Some("NIKON Z 6"));
        assert_eq!(info.camera.serial.as_deref(), Some("6001234"));
        assert_eq!(info.capture_time, Some(capture_time()));
        assert_eq!(info.capture_offset.as_deref(), Some("+02:00"));
    }
}

#[test]
fn the_exposure_and_the_lens_read_back_in_either_byte_order() {
    for byte_order in BOTH_BYTE_ORDERS {
        let shooting = read_back(&full_facts(), byte_order).shooting;

        assert_eq!(shooting.shutter_text().as_deref(), Some("1/250"));
        assert_eq!(shooting.f_number, Some(2.8));
        assert_eq!(shooting.iso, Some(1600));
        assert_eq!(shooting.focal_length_millimetres, Some(70.0));
        assert_eq!(shooting.lens.as_deref(), Some("NIKKOR Z 24-70mm f/2.8 S"));
        let bias = shooting.exposure_compensation_stops.unwrap();
        assert!((bias + 2.0 / 3.0).abs() < 1e-6);
    }
}

#[test]
fn the_written_orientation_is_upright_and_the_size_is_the_output_size() {
    for byte_order in BOTH_BYTE_ORDERS {
        let info = read_back(&full_facts(), byte_order);

        assert_eq!(info.orientation, Orientation::Normal);
        assert_eq!(info.pixel_size, Some((1920, 1280)));
    }
}

#[test]
fn the_gps_fix_reads_back_with_its_hemispheres_altitude_and_utc_time() {
    for byte_order in BOTH_BYTE_ORDERS {
        let fix = read_back(&full_facts(), byte_order).gps.unwrap();

        assert!((fix.latitude_degrees - 59.329_323).abs() < 1e-6);
        assert!((fix.longitude_degrees + 18.068_581).abs() < 1e-6);
        assert_eq!(fix.altitude_metres, Some(-12.5));
        assert_eq!(fix.utc_date, NaiveDate::from_ymd_opt(2026, 10, 3));
        assert_eq!(fix.utc_time, NaiveTime::from_hms_milli_opt(16, 13, 15, 500));
    }
}

#[test]
fn a_fix_with_only_a_position_writes_only_the_position() {
    let facts = ExifFacts {
        gps: Some(GpsFix {
            latitude_degrees: -33.8688,
            longitude_degrees: 151.2093,
            ..GpsFix::default()
        }),
        ..bare_facts()
    };

    let fix = read_back(&facts, ExifByteOrder::LittleEndian).gps.unwrap();

    assert!((fix.latitude_degrees + 33.8688).abs() < 1e-6);
    assert!((fix.longitude_degrees - 151.2093).abs() < 1e-6);
    assert_eq!(
        (fix.altitude_metres, fix.utc_date, fix.utc_time),
        (None, None, None)
    );
}

#[test]
fn an_altitude_that_does_not_fit_a_rational_is_left_out_instead_of_written_as_zero() {
    for altitude_metres in [1e12, -1e12, f64::MAX] {
        let facts = ExifFacts {
            gps: Some(GpsFix {
                altitude_metres: Some(altitude_metres),
                ..stockholm()
            }),
            ..bare_facts()
        };
        let tiff = encode_exif_tiff(&facts, ExifByteOrder::LittleEndian);
        let first_ifd = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
        let gps_ifd = tag_value(&tiff, first_ifd, 0x8825).unwrap() as usize;

        assert_eq!(entry_start(&tiff, gps_ifd, 0x0005), None);
        assert_eq!(entry_start(&tiff, gps_ifd, 0x0006), None);
        assert_eq!(
            read_back(&facts, ExifByteOrder::LittleEndian)
                .gps
                .unwrap()
                .altitude_metres,
            None
        );
    }
}

#[test]
fn sea_level_is_written_as_zero_metres() {
    let facts = ExifFacts {
        gps: Some(GpsFix {
            altitude_metres: Some(0.0),
            ..stockholm()
        }),
        ..bare_facts()
    };

    let fix = read_back(&facts, ExifByteOrder::LittleEndian).gps.unwrap();

    assert_eq!(fix.altitude_metres, Some(0.0));
}

#[test]
fn a_photo_without_a_fix_has_no_gps_directory() {
    let tiff = encode_exif_tiff(&bare_facts(), ExifByteOrder::LittleEndian);

    assert_eq!(RawInfo::from_bytes(&tiff).unwrap().gps, None);
    assert!(!tiff.windows(2).any(|pair| pair == 0x8825u16.to_le_bytes()));
}

#[test]
fn facts_the_source_lacks_are_left_out_rather_than_written_blank() {
    let info = read_back(&bare_facts(), ExifByteOrder::LittleEndian);

    assert_eq!(info.camera_make, None);
    assert_eq!(info.camera.model, None);
    assert_eq!(info.capture_time, None);
    assert_eq!(info.shooting, ShootingData::default());
    assert_eq!(info.pixel_size, Some((640, 480)));
}

#[test]
fn a_capture_time_without_subseconds_writes_none() {
    let whole_second = capture_time().with_nanosecond_zero();
    let facts = ExifFacts {
        capture_time: Some(whole_second),
        ..bare_facts()
    };
    let tiff = encode_exif_tiff(&facts, ExifByteOrder::LittleEndian);

    assert_eq!(
        RawInfo::from_bytes(&tiff).unwrap().capture_time,
        Some(whole_second)
    );
    assert!(!tiff.windows(2).any(|pair| pair == 0x9291u16.to_le_bytes()));
}

trait WithoutSubseconds {
    fn with_nanosecond_zero(self) -> NaiveDateTime;
}

impl WithoutSubseconds for NaiveDateTime {
    fn with_nanosecond_zero(self) -> NaiveDateTime {
        self.date()
            .and_time(NaiveTime::from_hms_opt(18, 13, 16).unwrap())
    }
}

#[test]
fn an_iso_above_what_a_short_holds_is_kept_in_the_iso_speed_tag() {
    let facts = ExifFacts {
        shooting: ShootingData {
            iso: Some(204_800),
            ..ShootingData::default()
        },
        ..bare_facts()
    };

    let shooting = read_back(&facts, ExifByteOrder::LittleEndian).shooting;

    assert_eq!(shooting.iso, Some(65_535));
    let tiff = encode_exif_tiff(&facts, ExifByteOrder::LittleEndian);
    assert!(tiff.windows(4).any(|word| word == 204_800u32.to_le_bytes()));
}

#[test]
fn the_color_space_says_srgb_or_uncalibrated() {
    let color_space_of = |color_space| {
        let facts = ExifFacts {
            color_space,
            ..bare_facts()
        };
        let tiff = encode_exif_tiff(&facts, ExifByteOrder::LittleEndian);
        let tag = 0xA001u16.to_le_bytes();
        let at = tiff.windows(2).position(|pair| pair == tag).unwrap();
        u16::from_le_bytes([tiff[at + 8], tiff[at + 9]])
    };

    assert_eq!(color_space_of(ExifColorSpace::Srgb), 1);
    assert_eq!(color_space_of(ExifColorSpace::Uncalibrated), 0xFFFF);
}

#[test]
fn every_directory_lists_its_tags_in_ascending_order_with_even_offsets() {
    let tiff = encode_exif_tiff(&full_facts(), ExifByteOrder::LittleEndian);

    for ifd_start in directory_starts(&tiff) {
        let count = u16::from_le_bytes([tiff[ifd_start], tiff[ifd_start + 1]]) as usize;
        let tags: Vec<u16> = (0..count)
            .map(|index| ifd_start + 2 + index * 12)
            .map(|entry| u16::from_le_bytes([tiff[entry], tiff[entry + 1]]))
            .collect();
        assert!(tags.windows(2).all(|pair| pair[0] < pair[1]), "{tags:?}");
    }
    assert_eq!(tiff.len() % 2, 0);
}

fn directory_starts(tiff: &[u8]) -> Vec<usize> {
    let main = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let pointer_to = |tag: u16| {
        let count = u16::from_le_bytes([tiff[main], tiff[main + 1]]) as usize;
        (0..count)
            .map(|index| main + 2 + index * 12)
            .find(|entry| u16::from_le_bytes([tiff[*entry], tiff[*entry + 1]]) == tag)
            .map(|entry| {
                u32::from_le_bytes(tiff[entry + 8..entry + 12].try_into().unwrap()) as usize
            })
    };
    [Some(main), pointer_to(0x8769), pointer_to(0x8825)]
        .into_iter()
        .flatten()
        .collect()
}

#[test]
fn numbers_become_the_exact_fractions_a_camera_would_write() {
    assert_eq!(closest_ratio(1.0 / 8000.0), (1, 8000));
    assert_eq!(closest_ratio(2.8), (14, 5));
    assert_eq!(closest_ratio(30.0), (30, 1));
    assert_eq!(closest_ratio(0.3), (3, 10));
    assert_eq!(signed_ratio(-2.0 / 3.0), Some((-2, 3)));
    assert_eq!(signed_ratio(0.0), Some((0, 1)));
    assert_eq!(unsigned_ratio(0.0), None);
    assert_eq!(unsigned_ratio(f64::NAN), None);
}

#[test]
fn a_degree_is_split_into_whole_degrees_minutes_and_seconds_without_rounding_up_to_sixty() {
    let parts = degrees_minutes_seconds(10.999_999_999_9);

    assert_eq!(parts[0], (11, 1));
    assert_eq!(parts[1], (0, 1));
    assert_eq!(parts[2].0, 0);
    assert_eq!(degrees_minutes_seconds(-59.5)[1], (30, 1));
}

#[test]
fn text_with_a_nul_in_it_is_written_without_it() {
    let facts = ExifFacts {
        camera_make: Some("NI\0KON".to_owned()),
        ..bare_facts()
    };

    let info = read_back(&facts, ExifByteOrder::LittleEndian);

    assert_eq!(info.camera_make.as_deref(), Some("NIKON"));
}

fn adobe_rgb_facts() -> ExifFacts {
    ExifFacts {
        color_space: ExifColorSpace::AdobeRgb,
        ..full_facts()
    }
}

fn interoperability_index_of(tiff: &[u8]) -> Option<String> {
    let first_ifd = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let exif_ifd = tag_value(tiff, first_ifd, 0x8769)? as usize;
    let interoperability_ifd = tag_value(tiff, exif_ifd, 0xA005)? as usize;
    let entry = entry_start(tiff, interoperability_ifd, 0x0001)?;
    Some(String::from_utf8_lossy(&tiff[entry + 8..entry + 11]).into_owned())
}

fn entry_start(tiff: &[u8], ifd_start: usize, wanted: u16) -> Option<usize> {
    let count = u16::from_le_bytes([tiff[ifd_start], tiff[ifd_start + 1]]) as usize;
    (0..count)
        .map(|index| ifd_start + 2 + index * 12)
        .find(|entry| u16::from_le_bytes([tiff[*entry], tiff[*entry + 1]]) == wanted)
}

fn tag_value(tiff: &[u8], ifd_start: usize, wanted: u16) -> Option<u32> {
    let entry = entry_start(tiff, ifd_start, wanted)?;
    Some(u32::from_le_bytes(
        tiff[entry + 8..entry + 12].try_into().unwrap(),
    ))
}

#[test]
fn an_adobe_rgb_photo_is_marked_uncalibrated_with_the_r03_option_file_index() {
    let tiff = encode_exif_tiff(&adobe_rgb_facts(), ExifByteOrder::LittleEndian);
    let first_ifd = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let exif_ifd = tag_value(&tiff, first_ifd, 0x8769).unwrap() as usize;

    assert_eq!(tag_value(&tiff, exif_ifd, 0xA001), Some(0xFFFF));
    assert_eq!(interoperability_index_of(&tiff).as_deref(), Some("R03"));
}

#[test]
fn the_other_color_spaces_write_no_interoperability_directory() {
    for color_space in [ExifColorSpace::Srgb, ExifColorSpace::Uncalibrated] {
        let facts = ExifFacts {
            color_space,
            ..full_facts()
        };

        let tiff = encode_exif_tiff(&facts, ExifByteOrder::LittleEndian);

        assert_eq!(interoperability_index_of(&tiff), None);
    }
}

#[test]
fn an_adobe_rgb_photo_with_gps_still_reads_back_whole_in_either_byte_order() {
    for byte_order in BOTH_BYTE_ORDERS {
        let info = read_back(&adobe_rgb_facts(), byte_order);

        assert_eq!(
            info.color_space,
            Some(photorig_preview::CameraColorSpace::AdobeRgb)
        );
        assert_eq!(info.capture_time, Some(capture_time()));
        assert_eq!(info.gps.map(|fix| fix.altitude_metres), Some(Some(-12.5)));
    }
}

#[test]
fn an_srgb_photo_reads_back_as_srgb_and_an_uncalibrated_one_as_uncalibrated() {
    let color_space_of = |color_space| {
        let facts = ExifFacts {
            color_space,
            ..bare_facts()
        };
        read_back(&facts, ExifByteOrder::LittleEndian).color_space
    };

    assert_eq!(
        color_space_of(ExifColorSpace::Srgb),
        Some(photorig_preview::CameraColorSpace::Srgb)
    );
    assert_eq!(
        color_space_of(ExifColorSpace::Uncalibrated),
        Some(photorig_preview::CameraColorSpace::Uncalibrated)
    );
}

#[test]
fn the_tags_a_jpeg_exif_block_must_have_are_written() {
    let tiff = encode_exif_tiff(&bare_facts(), ExifByteOrder::LittleEndian);
    let first_ifd = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let exif_ifd = tag_value(&tiff, first_ifd, 0x8769).unwrap() as usize;

    assert_eq!(tag_value(&tiff, first_ifd, 0x0213), Some(1));
    assert_eq!(
        tag_value(&tiff, exif_ifd, 0x9000),
        Some(u32::from_le_bytes(*b"0231"))
    );
    assert_eq!(
        tag_value(&tiff, exif_ifd, 0x9101),
        Some(u32::from_le_bytes([1, 2, 3, 0]))
    );
}
