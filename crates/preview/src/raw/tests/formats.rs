use super::*;

const NEW_SUBFILE_TYPE: u16 = 0x00FE;
const MAKE: u16 = 0x010F;
const REDUCED_RESOLUTION: u32 = 1;
const FULL_RESOLUTION: u32 = 0;
const OLD_STYLE_JPEG: u16 = 6;
const JPEG: u16 = 7;
const UNCOMPRESSED: u16 = 1;
const RGB: u16 = 2;
const SEMANTIC_MASK_COMPRESSION: u16 = 34892;
const COLOR_FILTER_ARRAY: u16 = 32803;
const SEMANTIC_MASK: u16 = 52527;
const Y_CB_CR: u16 = 6;
const PANASONIC_RW2_MAGIC: u16 = 0x0055;
const OLYMPUS_ORF_MAGIC: u16 = 0x4F52;
const PREVIEW_SIZE: (u32, u32) = (960, 640);

fn lossless_jpeg_header(width: u16, height: u16) -> Vec<u8> {
    let mut header = vec![0xFF, 0xD8, 0xFF, 0xC3, 0x00, 0x0B, 0x08];
    header.extend(height.to_be_bytes());
    header.extend(width.to_be_bytes());
    header.extend([0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
    header
}

fn jpeg_previews(info: &RawInfo) -> Vec<(u32, u32)> {
    info.previews
        .iter()
        .filter(|preview| preview.format == PreviewFormat::Jpeg)
        .map(|preview| (preview.width, preview.height))
        .collect()
}

pub(super) fn camera_tags(make: &'static str, model: &'static str) -> Vec<(u16, TagValue)> {
    vec![
        (MAKE, TagValue::Ascii(make)),
        (tag::MODEL, TagValue::Ascii(model)),
    ]
}

fn exif_capture_tags() -> Vec<(u16, TagValue)> {
    vec![
        (
            tag::DATE_TIME_ORIGINAL,
            TagValue::Ascii("2026:10:03 18:13:16"),
        ),
        (tag::EXPOSURE_TIME, TagValue::Rational(vec![(1, 250)])),
    ]
}

fn canon_like_cr2() -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let thumbnail = solid_jpeg(160, 120);
    let thumbnail_offset = writer.append(&thumbnail);
    let lossless = lossless_jpeg_header(2960, 3950);
    let lossless_offset = writer.append(&lossless);
    let sensor_ifd = writer.append_ifd(
        vec![
            (tag::COMPRESSION, TagValue::Short(vec![OLD_STYLE_JPEG])),
            (tag::STRIP_OFFSETS, TagValue::Long(vec![lossless_offset])),
            (
                tag::STRIP_BYTE_COUNTS,
                TagValue::Long(vec![lossless.len() as u32]),
            ),
        ],
        0,
    );
    let thumbnail_ifd = writer.append_ifd(jpeg_tags(thumbnail_offset, &thumbnail), sensor_ifd);
    let preview = solid_jpeg(PREVIEW_SIZE.0, PREVIEW_SIZE.1);
    let preview_offset = writer.append(&preview);
    let mut exif_tags = exif_capture_tags();
    exif_tags.push((tag::PIXEL_X_DIMENSION, TagValue::Short(vec![5760])));
    exif_tags.push((tag::PIXEL_Y_DIMENSION, TagValue::Short(vec![3840])));
    let exif_ifd = writer.append_ifd(exif_tags, 0);
    let mut main_tags = camera_tags("Canon", "Canon EOS 5D Mark III");
    main_tags.extend([
        (tag::COMPRESSION, TagValue::Short(vec![OLD_STYLE_JPEG])),
        (tag::STRIP_OFFSETS, TagValue::Long(vec![preview_offset])),
        (
            tag::STRIP_BYTE_COUNTS,
            TagValue::Long(vec![preview.len() as u32]),
        ),
        (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
    ]);
    let main_ifd = writer.append_ifd(main_tags, thumbnail_ifd);
    writer.finish(main_ifd)
}

#[test]
fn reads_a_jpeg_preview_stored_as_a_strip_and_skips_lossless_sensor_data() {
    let info = RawInfo::from_bytes(&canon_like_cr2()).unwrap();

    assert_eq!(jpeg_previews(&info), vec![(160, 120), PREVIEW_SIZE]);
    assert_eq!(info.camera_make.as_deref(), Some("Canon"));
    assert_eq!(info.camera.model.as_deref(), Some("Canon EOS 5D Mark III"));
    assert_eq!(info.pixel_size, Some((5760, 3840)));
    assert_eq!(
        info.capture_time,
        Some(capture_time_on_fixture_day(18, 13, 16, 0))
    );
}

#[test]
fn ignores_an_uncompressed_preview_whose_pixel_count_overflows() {
    let mut writer = TiffWriter::new(Little);
    let strip_offset = writer.append(&[7; 3]);
    let main_ifd = writer.append_ifd(
        vec![
            (tag::IMAGE_WIDTH, TagValue::Long(vec![u32::MAX])),
            (tag::IMAGE_HEIGHT, TagValue::Long(vec![u32::MAX])),
            (tag::BITS_PER_SAMPLE, TagValue::Short(vec![8])),
            (tag::COMPRESSION, TagValue::Short(vec![UNCOMPRESSED])),
            (tag::PHOTOMETRIC, TagValue::Short(vec![RGB])),
            (tag::SAMPLES_PER_PIXEL, TagValue::Short(vec![3])),
            (tag::STRIP_OFFSETS, TagValue::Long(vec![strip_offset])),
            (tag::STRIP_BYTE_COUNTS, TagValue::Long(vec![3])),
        ],
        0,
    );

    let info = RawInfo::from_bytes(&writer.finish(main_ifd)).unwrap();

    assert!(info.previews.is_empty());
}

#[test]
fn refuses_to_expand_an_uncompressed_preview_whose_pixel_count_overflows() {
    let preview = Preview {
        kind: PreviewKind::SubIfdPreview,
        format: PreviewFormat::UncompressedRgb,
        file_offset: 0,
        byte_length: 0,
        width: u32::MAX,
        height: u32::MAX,
    };

    assert!(preview.decode(&[], Some(8)).is_err());
}

fn dng(byte_order: ByteOrder) -> Vec<u8> {
    let mut writer = TiffWriter::new(byte_order);
    let preview = solid_jpeg(PREVIEW_SIZE.0, PREVIEW_SIZE.1);
    let preview_offset = writer.append(&preview);
    let preview_ifd = writer.append_ifd(
        vec![
            (NEW_SUBFILE_TYPE, TagValue::Long(vec![REDUCED_RESOLUTION])),
            (tag::COMPRESSION, TagValue::Short(vec![JPEG])),
            (tag::PHOTOMETRIC, TagValue::Short(vec![Y_CB_CR])),
            (tag::STRIP_OFFSETS, TagValue::Long(vec![preview_offset])),
            (
                tag::STRIP_BYTE_COUNTS,
                TagValue::Long(vec![preview.len() as u32]),
            ),
        ],
        0,
    );
    let mask = solid_jpeg(64, 48);
    let mask_offset = writer.append(&mask);
    let mask_ifd = writer.append_ifd(
        vec![
            (NEW_SUBFILE_TYPE, TagValue::Long(vec![0x10004])),
            (
                tag::COMPRESSION,
                TagValue::Short(vec![SEMANTIC_MASK_COMPRESSION]),
            ),
            (tag::PHOTOMETRIC, TagValue::Short(vec![SEMANTIC_MASK])),
            (tag::STRIP_OFFSETS, TagValue::Long(vec![mask_offset])),
            (
                tag::STRIP_BYTE_COUNTS,
                TagValue::Long(vec![mask.len() as u32]),
            ),
        ],
        0,
    );
    let sensor_data = lossless_jpeg_header(3880, 2920);
    let sensor_offset = writer.append(&sensor_data);
    let sensor_ifd = writer.append_ifd(
        vec![
            (NEW_SUBFILE_TYPE, TagValue::Long(vec![FULL_RESOLUTION])),
            (tag::COMPRESSION, TagValue::Short(vec![JPEG])),
            (tag::PHOTOMETRIC, TagValue::Short(vec![COLOR_FILTER_ARRAY])),
            (tag::STRIP_OFFSETS, TagValue::Long(vec![sensor_offset])),
            (
                tag::STRIP_BYTE_COUNTS,
                TagValue::Long(vec![sensor_data.len() as u32]),
            ),
            (
                tag::DEFAULT_CROP_SIZE,
                TagValue::Rational(vec![(3866, 1), (2908, 1)]),
            ),
        ],
        0,
    );
    let exif_ifd = writer.append_ifd(exif_capture_tags(), 0);
    let mut main_tags = camera_tags("Google", "Pixel 7 Pro");
    main_tags.extend([
        (NEW_SUBFILE_TYPE, TagValue::Long(vec![REDUCED_RESOLUTION])),
        (tag::ORIENTATION, TagValue::Short(vec![3])),
        (
            tag::SUB_IFDS,
            TagValue::Long(vec![sensor_ifd, preview_ifd, mask_ifd]),
        ),
        (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
    ]);
    let main_ifd = writer.append_ifd(main_tags, 0);
    writer.finish(main_ifd)
}

#[test]
fn finds_the_dng_preview_in_a_sub_ifd_and_the_size_in_the_default_crop() {
    for byte_order in [Little, Big] {
        let info = RawInfo::from_bytes(&dng(byte_order)).unwrap();

        assert_eq!(jpeg_previews(&info), vec![PREVIEW_SIZE], "{byte_order:?}");
        assert_eq!(info.previews[0].kind, PreviewKind::SubIfdPreview);
        assert_eq!(info.pixel_size, Some((3866, 2908)), "{byte_order:?}");
        assert_eq!(info.orientation, Orientation::Rotate180);
        assert_eq!(info.camera.model.as_deref(), Some("Pixel 7 Pro"));
    }
}

fn dng_of_a_sensor(frame_tags: Vec<(u16, TagValue)>) -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let mut sensor_tags = vec![
        (NEW_SUBFILE_TYPE, TagValue::Long(vec![FULL_RESOLUTION])),
        (tag::IMAGE_WIDTH, TagValue::Long(vec![6120])),
        (tag::IMAGE_HEIGHT, TagValue::Long(vec![4016])),
    ];
    sensor_tags.extend(frame_tags);
    let sensor_ifd = writer.append_ifd(sensor_tags, 0);
    let exif_ifd = writer.append_ifd(
        vec![
            (tag::PIXEL_X_DIMENSION, TagValue::Long(vec![6120])),
            (tag::PIXEL_Y_DIMENSION, TagValue::Long(vec![4016])),
        ],
        0,
    );
    let main_ifd = writer.append_ifd(
        vec![
            (NEW_SUBFILE_TYPE, TagValue::Long(vec![REDUCED_RESOLUTION])),
            (tag::DNG_VERSION, TagValue::Undefined(vec![1, 4, 0, 0])),
            (tag::SUB_IFDS, TagValue::Long(vec![sensor_ifd])),
            (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
        ],
        0,
    );
    writer.finish(main_ifd)
}

#[test]
fn a_dngs_size_is_the_frame_its_crop_is_a_fraction_of() {
    let active_area = || (tag::ACTIVE_AREA, TagValue::Long(vec![8, 16, 4008, 6016]));
    let default_crop = || (tag::DEFAULT_CROP_SIZE, TagValue::Long(vec![5976, 3984]));
    let tall_pixels = (tag::DEFAULT_SCALE, TagValue::Rational(vec![(1, 1), (3, 2)]));
    let cases = [
        (
            "default crop",
            vec![active_area(), default_crop()],
            (5976, 3984),
        ),
        ("scaled", vec![default_crop(), tall_pixels], (5976, 5976)),
        ("active area", vec![active_area()], (6000, 4000)),
        ("whole image", vec![], (6120, 4016)),
    ];
    for (name, frame_tags, frame) in cases {
        let info = RawInfo::from_bytes(&dng_of_a_sensor(frame_tags)).unwrap();

        assert_eq!(info.pixel_size, Some(frame), "{name}");
    }
}

const UNDEFINED: u16 = 7;
const ASCII: u16 = 2;
const JPG_FROM_RAW: u16 = 0x002E;
const PANASONIC_LENS_TYPE: u16 = 0x0051;
const SENSOR_BORDERS: [(u16, u16); 4] = [(0x0004, 8), (0x0005, 12), (0x0006, 3896), (0x0007, 5196)];
const PANASONIC_LENS: &str = "LUMIX G VARIO 12-35/F2.8";

fn stored(value_type: u16, offset: u32, count: usize) -> TagValue {
    TagValue::Stored {
        value_type,
        count: count as u32,
        offset,
    }
}

fn embedded_exif_tiff() -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let lens = format!("{PANASONIC_LENS}\0");
    let lens_offset = writer.append(lens.as_bytes());
    let note_start = writer.append(b"Panasonic\0\0\0");
    writer.append_ifd(
        vec![(PANASONIC_LENS_TYPE, stored(ASCII, lens_offset, lens.len()))],
        0,
    );
    let note_length = writer.bytes.len() - note_start as usize;
    let mut exif_tags = exif_capture_tags();
    exif_tags.extend([
        (tag::ISO, TagValue::Short(vec![400])),
        (tag::PIXEL_X_DIMENSION, TagValue::Short(vec![1920])),
        (tag::PIXEL_Y_DIMENSION, TagValue::Short(vec![1440])),
        (tag::MAKER_NOTE, stored(UNDEFINED, note_start, note_length)),
    ]);
    let exif_ifd = writer.append_ifd(exif_tags, 0);
    let mut main_tags = camera_tags("Panasonic", "DC-GH5");
    main_tags.push((tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])));
    let main_ifd = writer.append_ifd(main_tags, 0);
    writer.finish(main_ifd)
}

fn panasonic_raw(magic: u16) -> Vec<u8> {
    let mut writer = TiffWriter::with_magic(Little, magic);
    let embedded_jpeg = with_exif_segment(
        &solid_jpeg(PREVIEW_SIZE.0, PREVIEW_SIZE.1),
        &embedded_exif_tiff(),
    );
    let exif_ifd = writer.append_ifd(exif_capture_tags(), 0);
    let mut main_tags = camera_tags("Panasonic", "DC-GH5");
    main_tags.extend(
        SENSOR_BORDERS
            .iter()
            .map(|&(border, value)| (border, TagValue::Short(vec![value]))),
    );
    main_tags.extend([
        (JPG_FROM_RAW, TagValue::Undefined(embedded_jpeg)),
        (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
    ]);
    let main_ifd = writer.append_ifd(main_tags, 0);
    writer.finish(main_ifd)
}

#[test]
fn opens_panasonic_rw2_by_its_own_magic_and_fills_gaps_from_the_embedded_jpeg() {
    let info = RawInfo::from_bytes(&panasonic_raw(PANASONIC_RW2_MAGIC)).unwrap();

    assert_eq!(jpeg_previews(&info), vec![PREVIEW_SIZE]);
    assert_eq!(info.previews[0].kind, PreviewKind::JpgFromRawTag);
    assert_eq!(info.shooting.shutter_text().as_deref(), Some("1/250"));
    assert_eq!(info.shooting.iso, Some(400));
    assert_eq!(info.lens.as_deref(), Some(PANASONIC_LENS));
    assert_eq!(info.shooting.lens.as_deref(), Some(PANASONIC_LENS));
    assert_eq!(info.pixel_size, Some((5184, 3888)));
}

#[test]
fn only_a_panasonic_file_carries_a_jpeg_in_the_jpg_from_raw_tag() {
    let info = RawInfo::from_bytes(&panasonic_raw(42)).unwrap();

    assert!(info.previews.is_empty());
    assert_eq!(info.shooting.iso, None);
}

fn byte_order_marker(byte_order: ByteOrder) -> &'static [u8; 2] {
    match byte_order {
        Little => b"II",
        Big => b"MM",
    }
}

enum OlympusSections {
    Pointed,
    StoredInPlace,
}

fn olympus_note(
    byte_order: ByteOrder,
    sections: &OlympusSections,
    color_space_code: Option<u16>,
) -> Vec<u8> {
    let prefix = [
        b"OLYMPUS\0".as_slice(),
        byte_order_marker(byte_order),
        &[3, 0],
    ]
    .concat();
    let mut note = TiffWriter::with_prefix(byte_order, &prefix);
    let note_ifd = note.reserve_inline_ifd(2);
    let preview = solid_jpeg(PREVIEW_SIZE.0, PREVIEW_SIZE.1);
    let preview_offset = note.append(&preview);
    let mut camera_settings = vec![
        (0x0100, TagValue::Long(vec![1])),
        (0x0101, TagValue::Long(vec![preview_offset])),
        (0x0102, TagValue::Long(vec![preview.len() as u32])),
    ];
    camera_settings.extend(color_space_code.map(|code| (0x0507, TagValue::Short(vec![code]))));
    let image_processing = vec![
        (0x0614, TagValue::Long(vec![5184])),
        (0x0615, TagValue::Long(vec![3888])),
    ];
    let section_tags = [(0x2020, camera_settings), (0x2040, image_processing)]
        .into_iter()
        .map(|(section, tags)| match sections {
            OlympusSections::Pointed => (section, TagValue::IfdPointer(note.append_ifd(tags, 0))),
            OlympusSections::StoredInPlace => {
                let section_bytes = TiffWriter::inline_ifd_bytes(byte_order, tags);
                let offset = note.append(&section_bytes);
                (section, stored(UNDEFINED, offset, section_bytes.len()))
            }
        })
        .collect();
    note.fill_inline_ifd(note_ifd, section_tags);
    note.into_bytes()
}

fn olympus_orf(
    byte_order: ByteOrder,
    sections: &OlympusSections,
    color_space_code: Option<u16>,
) -> Vec<u8> {
    let mut writer = TiffWriter::with_magic(byte_order, OLYMPUS_ORF_MAGIC);
    let mut exif_tags = exif_capture_tags();
    exif_tags.extend([
        (tag::LENS_MODEL, TagValue::Ascii("OLYMPUS M.12-40mm F2.8")),
        (
            tag::MAKER_NOTE,
            TagValue::Undefined(olympus_note(byte_order, sections, color_space_code)),
        ),
    ]);
    let exif_ifd = writer.append_ifd(exif_tags, 0);
    let mut main_tags = camera_tags("OLYMPUS CORPORATION", "E-M1MarkII");
    main_tags.push((tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])));
    let main_ifd = writer.append_ifd(main_tags, 0);
    writer.finish(main_ifd)
}

#[test]
fn opens_olympus_orf_by_its_magic_and_finds_the_preview_in_the_maker_note() {
    for byte_order in [Little, Big] {
        for sections in [OlympusSections::Pointed, OlympusSections::StoredInPlace] {
            let info = RawInfo::from_bytes(&olympus_orf(byte_order, &sections, None)).unwrap();

            assert_eq!(jpeg_previews(&info), vec![PREVIEW_SIZE], "{byte_order:?}");
            assert_eq!(info.previews[0].kind, PreviewKind::MakerNotePreview);
            assert_eq!(info.pixel_size, Some((5184, 3888)), "{byte_order:?}");
            assert_eq!(info.lens.as_deref(), Some("OLYMPUS M.12-40mm F2.8"));
        }
    }
}

#[test]
fn reads_the_color_space_an_olympus_camera_notes_beside_an_uncalibrated_exif_tag() {
    for (code, expected) in [(0, CameraColorSpace::Srgb), (1, CameraColorSpace::AdobeRgb)] {
        let orf = olympus_orf(Little, &OlympusSections::Pointed, Some(code));

        let info = RawInfo::from_bytes(&orf).unwrap();

        assert_eq!(info.color_space, Some(expected), "{code}");
    }
}

fn pentax_preview_tags(preview_offset: u32, preview: &[u8]) -> Vec<(u16, TagValue)> {
    vec![
        (0x0003, TagValue::Long(vec![preview.len() as u32])),
        (0x0004, TagValue::Long(vec![preview_offset])),
    ]
}

fn pentax_pef_with_note_based_offsets() -> Vec<u8> {
    let mut note = TiffWriter::with_prefix(Little, b"PENTAX \0II");
    let note_ifd = note.reserve_inline_ifd(2);
    let preview = solid_jpeg(PREVIEW_SIZE.0, PREVIEW_SIZE.1);
    let preview_offset = note.append(&preview);
    note.fill_inline_ifd(note_ifd, pentax_preview_tags(preview_offset, &preview));
    finish_pentax_pef(TiffWriter::new(Little), note.into_bytes())
}

fn pentax_pef_with_file_based_offsets() -> Vec<u8> {
    let mut writer = TiffWriter::new(Big);
    let preview = solid_jpeg(PREVIEW_SIZE.0, PREVIEW_SIZE.1);
    let preview_offset = writer.append(&preview);
    let note_ifd = TiffWriter::inline_ifd_bytes(Big, pentax_preview_tags(preview_offset, &preview));
    finish_pentax_pef(writer, [b"AOC\0MM".as_slice(), &note_ifd].concat())
}

fn finish_pentax_pef(mut writer: TiffWriter, maker_note: Vec<u8>) -> Vec<u8> {
    let mut exif_tags = exif_capture_tags();
    exif_tags.push((tag::MAKER_NOTE, TagValue::Undefined(maker_note)));
    let exif_ifd = writer.append_ifd(exif_tags, 0);
    let mut main_tags = camera_tags("RICOH IMAGING COMPANY, LTD.", "PENTAX K-3");
    main_tags.push((tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])));
    let main_ifd = writer.append_ifd(main_tags, 0);
    writer.finish(main_ifd)
}

#[test]
fn finds_the_pentax_preview_in_new_and_old_maker_notes() {
    for file_bytes in [
        pentax_pef_with_note_based_offsets(),
        pentax_pef_with_file_based_offsets(),
    ] {
        let info = RawInfo::from_bytes(&file_bytes).unwrap();

        assert_eq!(jpeg_previews(&info), vec![PREVIEW_SIZE]);
        assert_eq!(info.previews[0].kind, PreviewKind::MakerNotePreview);
        assert_eq!(info.camera.model.as_deref(), Some("PENTAX K-3"));
    }
}

#[test]
fn recognizes_the_raw_formats_it_can_read_by_extension() {
    for readable in [
        "a.NEF", "a.nrw", "a.CR2", "a.CR3", "a.ARW", "a.dng", "a.ORF", "a.PEF", "a.RAF", "a.RW2",
        "a.srw",
    ] {
        assert!(is_readable_raw(Path::new(readable)), "{readable}");
    }
    for unreadable in ["a.x3f", "a.jpg", "a.xmp", "NEF"] {
        assert!(!is_readable_raw(Path::new(unreadable)), "{unreadable}");
    }
}
