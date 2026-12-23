use super::*;
use crate::raw::nikon::decryption::{DecryptionKey, decrypt_after_the_version};

const SHUTTER_COUNT: u32 = 41_876;
const DECRYPTION_SERIAL: u32 = 2_001_234;

fn exposure_tags() -> Vec<(u16, TagValue)> {
    vec![
        (tag::EXPOSURE_TIME, TagValue::Rational(vec![(1, 500)])),
        (tag::F_NUMBER, TagValue::Rational(vec![(280, 100)])),
        (tag::ISO, TagValue::Short(vec![1600])),
        (tag::EXPOSURE_BIAS, TagValue::SignedRational(vec![(-1, 3)])),
        (tag::FOCAL_LENGTH, TagValue::Rational(vec![(35, 1)])),
    ]
}

fn encrypted_lens_data(plain: &[u8]) -> TagValue {
    let key = DecryptionKey::new(DECRYPTION_SERIAL, SHUTTER_COUNT);
    TagValue::Undefined(decrypt_after_the_version(plain, key))
}

fn nef_with_encrypted_lens_data(plain: &[u8], lens_type: u8) -> Vec<u8> {
    SyntheticNef {
        maker_note_serial: "2001234",
        maker_note_extra_tags: vec![
            (
                tag::NIKON_SHUTTER_COUNT,
                TagValue::Long(vec![SHUTTER_COUNT]),
            ),
            (tag::NIKON_LENS_DATA, encrypted_lens_data(plain)),
            (tag::NIKON_LENS_TYPE, TagValue::Undefined(vec![lens_type])),
        ],
        ..Default::default()
    }
    .build()
}

fn d750_lens_data(key_fields: [u8; 7]) -> Vec<u8> {
    let mut plain = vec![0; 0x20];
    plain[..4].copy_from_slice(b"0204");
    plain[0x0C..0x13].copy_from_slice(&key_fields);
    plain
}

#[test]
fn reads_shutter_aperture_iso_compensation_and_focal_length_from_exif() {
    let file_bytes = SyntheticNef {
        exif_extra_tags: exposure_tags(),
        ..Default::default()
    }
    .build();

    let shooting = RawInfo::from_bytes(&file_bytes).unwrap().shooting;

    assert_eq!(
        shooting.exposure_summary(),
        "1/500  f/2.8  ISO 1600  \u{2212}0.3"
    );
    assert_eq!(shooting.focal_length_summary(), "35 mm");
}

#[test]
fn reads_exposure_from_big_endian_files_too() {
    let file_bytes = SyntheticNef {
        outer_byte_order: Big,
        exif_extra_tags: exposure_tags(),
        ..Default::default()
    }
    .build();

    let shooting = RawInfo::from_bytes(&file_bytes).unwrap().shooting;

    assert_eq!(
        shooting.exposure_summary(),
        "1/500  f/2.8  ISO 1600  \u{2212}0.3"
    );
}

#[test]
fn a_file_without_exposure_tags_has_no_shooting_values() {
    let shooting = RawInfo::from_bytes(&SyntheticNef::default().build())
        .unwrap()
        .shooting;

    assert_eq!(shooting.exposure_summary(), "");
    assert_eq!(shooting.focal_length_summary(), "");
}

#[test]
fn a_zero_denominator_or_zero_iso_reads_as_missing() {
    let file_bytes = SyntheticNef {
        exif_extra_tags: vec![
            (tag::EXPOSURE_TIME, TagValue::Rational(vec![(1, 0)])),
            (tag::ISO, TagValue::Short(vec![0])),
        ],
        ..Default::default()
    }
    .build();

    let shooting = RawInfo::from_bytes(&file_bytes).unwrap().shooting;

    assert_eq!(shooting.shutter_seconds, None);
    assert_eq!(shooting.iso, None);
}

#[test]
fn the_record_receives_the_shooting_values_with_the_lens() {
    let file_bytes = SyntheticNef {
        exif_lens_model: Some("NIKKOR Z 24-70mm f/2.8 S"),
        exif_extra_tags: exposure_tags(),
        ..Default::default()
    }
    .build();
    let info = RawInfo::from_bytes(&file_bytes).unwrap();
    let mut record = ImageRecord {
        id: ImageId(1),
        path: PathBuf::from("DSC_0001.NEF"),
        companion: None,
        voice_memo: None,
        source: None,
        capture_time: None,
        camera: CameraInfo::default(),
        orientation: Orientation::Normal,
        file_size: 5,
        tagged: false,
        rating: Rating::default(),
        label: None,
        shooting: Default::default(),
    };

    info.apply_to(&mut record);

    assert_eq!(record.shooting.iso, Some(1600));
    assert_eq!(
        record.shooting.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/2.8 S")
    );
}

#[test]
fn names_the_lens_from_the_encrypted_lens_data_of_a_d750() {
    let plain = d750_lens_data([0x93, 0x48, 0x37, 0x5C, 0x24, 0x24, 0x95]);
    let file_bytes = nef_with_encrypted_lens_data(&plain, 0x06);

    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    assert_eq!(
        info.lens.as_deref(),
        Some("AF-S Zoom-Nikkor 24-70mm f/2.8G ED")
    );
    assert_eq!(info.shooting.lens, info.lens);
}

#[test]
fn names_a_native_z_lens_from_the_encrypted_lens_data() {
    let mut plain = vec![0; 0x60];
    plain[..4].copy_from_slice(b"0800");
    plain[0x30..0x32].copy_from_slice(&13u16.to_le_bytes());
    plain[0x32] = 1;
    let file_bytes = nef_with_encrypted_lens_data(&plain, 0x00);

    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    assert_eq!(info.lens.as_deref(), Some("Nikkor Z 24-70mm f/2.8 S"));
}

#[test]
fn the_exif_lens_model_beats_the_lens_id_table() {
    let plain = d750_lens_data([0x93, 0x48, 0x37, 0x5C, 0x24, 0x24, 0x95]);
    let file_bytes = SyntheticNef {
        exif_lens_model: Some("Sigma 35mm F1.4 DG HSM | Art 012"),
        maker_note_serial: "2001234",
        maker_note_extra_tags: vec![
            (
                tag::NIKON_SHUTTER_COUNT,
                TagValue::Long(vec![SHUTTER_COUNT]),
            ),
            (tag::NIKON_LENS_DATA, encrypted_lens_data(&plain)),
            (tag::NIKON_LENS_TYPE, TagValue::Undefined(vec![0x06])),
        ],
        ..Default::default()
    }
    .build();

    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    assert_eq!(
        info.lens.as_deref(),
        Some("Sigma 35mm F1.4 DG HSM | Art 012")
    );
}

#[test]
fn without_a_shutter_count_the_lens_data_stays_locked_and_the_range_is_shown() {
    let plain = d750_lens_data([0x93, 0x48, 0x37, 0x5C, 0x24, 0x24, 0x95]);
    let file_bytes = SyntheticNef {
        maker_note_serial: "2001234",
        maker_note_lens_info: Some([(24, 1), (70, 1), (28, 10), (28, 10)]),
        maker_note_extra_tags: vec![
            (tag::NIKON_LENS_DATA, encrypted_lens_data(&plain)),
            (tag::NIKON_LENS_TYPE, TagValue::Undefined(vec![0x06])),
        ],
        ..Default::default()
    }
    .build();

    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    assert_eq!(info.lens.as_deref(), Some("24-70mm f/2.8"));
}

#[test]
fn a_lens_id_the_table_does_not_know_falls_back_to_the_range() {
    let plain = d750_lens_data([0xEE; 7]);
    let file_bytes = SyntheticNef {
        maker_note_lens_info: Some([(24, 1), (70, 1), (28, 10), (28, 10)]),
        maker_note_serial: "2001234",
        maker_note_extra_tags: vec![
            (
                tag::NIKON_SHUTTER_COUNT,
                TagValue::Long(vec![SHUTTER_COUNT]),
            ),
            (tag::NIKON_LENS_DATA, encrypted_lens_data(&plain)),
            (tag::NIKON_LENS_TYPE, TagValue::Undefined(vec![0x06])),
        ],
        ..Default::default()
    }
    .build();

    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    assert_eq!(info.lens.as_deref(), Some("24-70mm f/2.8"));
}

#[test]
fn reads_the_af_rectangle_of_a_z_6_from_the_maker_note() {
    let mut af_info = vec![0; 0x40];
    af_info[..4].copy_from_slice(b"0300");
    af_info[4] = 2;
    af_info[7] = 1;
    for (offset, value) in [
        (0x2A, 6048u16),
        (0x2C, 4024),
        (0x2E, 1512),
        (0x30, 2012),
        (0x32, 285),
        (0x34, 308),
    ] {
        af_info[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    let file_bytes = SyntheticNef {
        maker_note_extra_tags: vec![(tag::NIKON_AF_INFO_2, TagValue::Undefined(af_info))],
        ..Default::default()
    }
    .build();

    let focus = RawInfo::from_bytes(&file_bytes).unwrap().focus;

    let area = focus.primary.unwrap();
    assert!((area.center_x - 0.25).abs() < 0.001);
    assert!((area.center_y - 0.5).abs() < 0.001);
}

#[test]
fn reads_the_af_points_of_a_d5_from_a_big_endian_maker_note() {
    let mut af_info = vec![0; 0x60];
    af_info[..4].copy_from_slice(b"0101");
    af_info[6] = 7;
    af_info[0x44] = 1;
    af_info[8] = 0b0000_0011;
    let file_bytes = SyntheticNef {
        maker_note_byte_order: Big,
        maker_note_extra_tags: vec![(tag::NIKON_AF_INFO_2, TagValue::Undefined(af_info))],
        ..Default::default()
    }
    .build();

    let focus = RawInfo::from_bytes(&file_bytes).unwrap().focus;

    assert!(focus.is_known());
    assert_eq!(focus.others.len(), 1);
}

#[test]
fn a_file_without_af_info_has_no_focus_point() {
    let focus = RawInfo::from_bytes(&SyntheticNef::default().build())
        .unwrap()
        .focus;

    assert!(!focus.is_known());
}

const SHORT_VALUES: u16 = 3;
const LONG_VALUES: u16 = 4;

fn canon_raw_with_time_info(words: [i32; 4]) -> Vec<u8> {
    let value_bytes = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    raw_with_maker_note_value("Canon", b"", 0x0035, (LONG_VALUES, 4, value_bytes))
}

#[test]
fn reads_the_utc_offset_a_canon_dslr_notes_in_its_maker_note() {
    // Size, zone, city and daylight saving as an EOS-1D X Mark II, a 5D Mark IV and a camera set
    // to Kathmandu write them.
    for (words, expected) in [
        ([16, -300, 28, 60], "-05:00"),
        ([16, 60, 19, 0], "+01:00"),
        ([16, 345, 11, 0], "+05:45"),
        ([16, 0, 20, 0], "+00:00"),
    ] {
        let info = RawInfo::from_bytes(&canon_raw_with_time_info(words)).unwrap();

        assert_eq!(info.capture_offset.as_deref(), Some(expected), "{words:?}");
    }
}

#[test]
fn a_canon_time_zone_that_was_never_set_or_cannot_be_one_is_ignored() {
    for words in [[16, 0, 0, 0], [16, 900, 19, 0], [12, 60, 19, 0]] {
        let info = RawInfo::from_bytes(&canon_raw_with_time_info(words)).unwrap();

        assert_eq!(info.capture_offset, None, "{words:?}");
    }
}

fn raw_with_maker_note(
    make: &'static str,
    note_header: &[u8],
    note_tag: u16,
    words: &[u16],
) -> Vec<u8> {
    let value_bytes: Vec<u8> = words.iter().flat_map(|&word| word.to_le_bytes()).collect();
    let value = (SHORT_VALUES, words.len() as u32, value_bytes);
    raw_with_maker_note_value(make, note_header, note_tag, value)
}

fn raw_with_maker_note_value(
    make: &'static str,
    note_header: &[u8],
    note_tag: u16,
    (value_type, count, value_bytes): (u16, u32, Vec<u8>),
) -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let value_offset = writer.append(&value_bytes);
    let note_offset = writer.append(note_header);
    let value = TagValue::Stored {
        value_type,
        count,
        offset: value_offset,
    };
    writer.append_ifd(vec![(note_tag, value)], 0);
    let maker_note = TagValue::Stored {
        value_type: 7,
        count: 64,
        offset: note_offset,
    };
    let exif_ifd = writer.append_ifd(vec![(tag::MAKER_NOTE, maker_note)], 0);
    let main_ifd = writer.append_ifd(
        vec![
            (tag::MAKE, TagValue::Ascii(make)),
            (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
        ],
        0,
    );
    writer.finish(main_ifd)
}

#[test]
fn reads_focus_from_canon_and_sony_maker_notes_with_and_without_a_header() {
    // One point of 60 by 40 in the middle of 600 by 400, in focus.
    let canon_af_info = [0, 2, 1, 1, 600, 400, 600, 400, 60, 40, 0, 0, 1];
    let sony_focus_location = [600, 400, 150, 100];
    for (make, note_header, note_tag, words) in [
        ("Canon", &b""[..], 0x0026, &canon_af_info[..]),
        ("Canon", b"", 0x003C, &canon_af_info),
        ("SONY", b"", 0x2027, &sony_focus_location),
        ("SONY", b"SONY DSC \0\0\0", 0x2027, &sony_focus_location),
    ] {
        let file_bytes = raw_with_maker_note(make, note_header, note_tag, words);

        let focus = RawInfo::from_bytes(&file_bytes).unwrap().focus;

        assert!(focus.is_known(), "{make} {note_tag:#06x} {note_header:?}");
    }
}
