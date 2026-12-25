use super::*;

pub(super) const CANON_METADATA_UUID: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];
const CANON_PREVIEW_UUID: [u8; 16] = [
    0xEA, 0xF4, 0x2B, 0x5E, 0x1C, 0x98, 0x4B, 0x88, 0xB9, 0xFB, 0xB7, 0xDC, 0x40, 0x6E, 0x4D, 0x16,
];
const XMP_UUID: [u8; 16] = [
    0xBE, 0x7A, 0xCF, 0xCB, 0x97, 0xA9, 0x42, 0xE8, 0x9C, 0x71, 0x99, 0x94, 0x91, 0xE3, 0xAF, 0xAC,
];
const THUMBNAIL_SIZE: (u32, u32) = (160, 120);
const PREVIEW_SIZE: (u32, u32) = (480, 320);
const TRACK_SIZE: (u32, u32) = (1200, 800);
const PIXEL_SIZE: (u32, u32) = (6000, 4000);

pub(super) fn iso_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let box_length = u32::try_from(body.len() + 8).unwrap();
    [&box_length.to_be_bytes()[..], kind, body].concat()
}

pub(super) fn uuid_box(uuid: [u8; 16], body: &[u8]) -> Vec<u8> {
    iso_box(b"uuid", &[&uuid[..], body].concat())
}

fn jpeg_box_body(header_before_length: &[u8], jpeg: &[u8]) -> Vec<u8> {
    let jpeg_length = u32::try_from(jpeg.len()).unwrap();
    [header_before_length, &jpeg_length.to_be_bytes(), jpeg].concat()
}

pub(super) fn camera_tiff(orientation: u16) -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let mut tags = camera_tags_of("Canon", "Canon EOS R6");
    tags.push((tag::ORIENTATION, TagValue::Short(vec![orientation])));
    let ifd = writer.append_ifd(tags, 0);
    writer.finish(ifd)
}

fn camera_tags_of(make: &'static str, model: &'static str) -> Vec<(u16, TagValue)> {
    vec![
        (tag::MAKE, TagValue::Ascii(make)),
        (tag::MODEL, TagValue::Ascii(model)),
    ]
}

pub(super) fn exif_tiff() -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let ifd = writer.append_ifd(
        vec![
            (tag::EXPOSURE_TIME, TagValue::Rational(vec![(1, 250)])),
            (tag::F_NUMBER, TagValue::Rational(vec![(28, 10)])),
            (tag::ISO, TagValue::Short(vec![400])),
            (
                tag::DATE_TIME_ORIGINAL,
                TagValue::Ascii("2026:10:03 18:13:16"),
            ),
            (tag::SUBSEC_TIME_ORIGINAL, TagValue::Ascii("42")),
            (tag::PIXEL_X_DIMENSION, TagValue::Long(vec![PIXEL_SIZE.0])),
            (tag::PIXEL_Y_DIMENSION, TagValue::Long(vec![PIXEL_SIZE.1])),
            (tag::BODY_SERIAL, TagValue::Ascii("093022004357")),
            (tag::LENS_MODEL, TagValue::Ascii("RF70-200mm F2.8 L IS USM")),
        ],
        0,
    );
    writer.finish(ifd)
}

// One point of 60 by 40 in the middle of 600 by 400, in focus.
fn maker_note_tiff() -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let af_info = vec![0, 2, 1, 1, 600, 400, 600, 400, 60, 40, 0, 0, 1];
    let ifd = writer.append_ifd(vec![(0x0026, TagValue::Short(af_info))], 0);
    writer.finish(ifd)
}

pub(super) struct SyntheticCr3 {
    orientation: u16,
    with_camera_box: bool,
    with_exif_box: bool,
    maker_note_box: Option<Vec<u8>>,
}

impl Default for SyntheticCr3 {
    fn default() -> Self {
        Self {
            orientation: 1,
            with_camera_box: true,
            with_exif_box: true,
            maker_note_box: None,
        }
    }
}

impl SyntheticCr3 {
    pub(super) fn with_maker_note(maker_note: Vec<u8>) -> Self {
        Self {
            maker_note_box: Some(maker_note),
            ..Self::default()
        }
    }

    pub(super) fn build(&self) -> Vec<u8> {
        let track_jpeg = solid_jpeg(TRACK_SIZE.0, TRACK_SIZE.1);
        let header_with_placeholder = self.header_boxes(0, track_jpeg.len());
        let track_offset = header_with_placeholder.len() as u64 + 8;
        let mut file_bytes = self.header_boxes(track_offset, track_jpeg.len());
        file_bytes.extend(iso_box(b"mdat", &track_jpeg));
        file_bytes
    }

    fn header_boxes(&self, track_offset: u64, track_length: usize) -> Vec<u8> {
        let file_type = iso_box(b"ftyp", b"crx \0\0\0\x01crx isom");
        let movie = iso_box(
            b"moov",
            &[
                self.canon_metadata_box(),
                first_track(track_offset, track_length),
            ]
            .concat(),
        );
        [file_type, movie, preview_box()].concat()
    }

    fn canon_metadata_box(&self) -> Vec<u8> {
        let mut children = iso_box(b"CNCV", b"CanonCR3_001/01.09.00/00.00.00");
        if self.with_camera_box {
            children.extend(iso_box(b"CMT1", &camera_tiff(self.orientation)));
        }
        if self.with_exif_box {
            children.extend(iso_box(b"CMT2", &exif_tiff()));
        }
        if let Some(maker_note) = &self.maker_note_box {
            children.extend(iso_box(b"CMT3", maker_note));
        }
        children.extend(thumbnail_box());
        uuid_box(CANON_METADATA_UUID, &children)
    }
}

pub(super) fn with_xmp_box(cr3: Vec<u8>, packet: &str) -> Vec<u8> {
    [cr3, uuid_box(XMP_UUID, packet.as_bytes())].concat()
}

fn thumbnail_box() -> Vec<u8> {
    let (width, height) = THUMBNAIL_SIZE;
    let header = [
        &[0, 0, 0, 0][..],
        &(width as u16).to_be_bytes(),
        &(height as u16).to_be_bytes(),
    ]
    .concat();
    let body = jpeg_box_body(&header, &solid_jpeg(width, height));
    let with_trailing_flags = [&body[..12], &[0, 1, 0, 0], &body[12..]].concat();
    iso_box(b"THMB", &with_trailing_flags)
}

fn preview_box() -> Vec<u8> {
    let (width, height) = PREVIEW_SIZE;
    let header = [
        &[0, 0, 0, 0, 0, 1][..],
        &(width as u16).to_be_bytes(),
        &(height as u16).to_be_bytes(),
        &[0, 1],
    ]
    .concat();
    let preview = iso_box(b"PRVW", &jpeg_box_body(&header, &solid_jpeg(width, height)));
    let uuid_header = [0, 0, 0, 0, 0, 0, 0, 1];
    uuid_box(CANON_PREVIEW_UUID, &[&uuid_header[..], &preview].concat())
}

fn first_track(offset: u64, length: usize) -> Vec<u8> {
    let sample_sizes = [
        &[0; 4][..],
        &0u32.to_be_bytes(),
        &1u32.to_be_bytes(),
        &u32::try_from(length).unwrap().to_be_bytes(),
    ]
    .concat();
    let chunk_offsets = [&[0; 4][..], &1u32.to_be_bytes(), &offset.to_be_bytes()].concat();
    let sample_table = iso_box(
        b"stbl",
        &[
            iso_box(b"stsz", &sample_sizes),
            iso_box(b"co64", &chunk_offsets),
        ]
        .concat(),
    );
    let media = iso_box(b"mdia", &iso_box(b"minf", &sample_table));
    iso_box(b"trak", &[iso_box(b"tkhd", &[0; 84]), media].concat())
}

fn without_box(file_bytes: &[u8], kind: &[u8; 4]) -> Vec<u8> {
    let kind_position = file_bytes
        .windows(4)
        .position(|window| window == kind)
        .expect("the fixture holds the box");
    let mut renamed = file_bytes.to_vec();
    renamed[kind_position..kind_position + 4].copy_from_slice(b"free");
    renamed
}

#[test]
fn recognizes_a_canon_cr3_by_its_file_type_box() {
    let info = RawInfo::from_bytes(&SyntheticCr3::default().build()).unwrap();

    assert_eq!(info.camera_make.as_deref(), Some("Canon"));
}

#[test]
fn finds_the_thumbnail_the_preview_and_the_full_size_jpeg_of_the_first_track() {
    let info = RawInfo::from_bytes(&SyntheticCr3::default().build()).unwrap();

    assert_eq!(
        kinds_and_sizes(&info),
        [
            (PreviewKind::ThumbnailBox, 160, 120),
            (PreviewKind::PreviewBox, 480, 320),
            (PreviewKind::FirstTrack, 1200, 800),
        ]
    );
}

#[test]
fn reads_camera_and_orientation_from_cmt1() {
    let info = RawInfo::from_bytes(
        &SyntheticCr3 {
            orientation: 8,
            ..Default::default()
        }
        .build(),
    )
    .unwrap();

    assert_eq!(info.camera.model.as_deref(), Some("Canon EOS R6"));
    assert_eq!(info.orientation, Orientation::Rotate270);
}

#[test]
fn reads_capture_time_exposure_lens_serial_and_pixel_size_from_cmt2() {
    let info = RawInfo::from_bytes(&SyntheticCr3::default().build()).unwrap();

    assert_eq!(
        info.capture_time,
        NaiveDate::from_ymd_opt(2026, 10, 3).and_then(|day| day.and_hms_milli_opt(18, 13, 16, 420))
    );
    assert_eq!(info.camera.serial.as_deref(), Some("093022004357"));
    assert_eq!(info.lens.as_deref(), Some("RF70-200mm F2.8 L IS USM"));
    assert_eq!(info.shooting.shutter_seconds, Some(1.0 / 250.0));
    assert_eq!(info.shooting.f_number, Some(2.8));
    assert_eq!(info.shooting.iso, Some(400));
    assert_eq!(info.pixel_size, Some(PIXEL_SIZE));
}

#[test]
fn renders_the_right_preview_upright_from_bytes_and_from_a_file() {
    let file_bytes = SyntheticCr3 {
        orientation: 6,
        ..Default::default()
    }
    .build();
    let info = RawInfo::from_bytes(&file_bytes).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("IMG_0001.CR3");
    std::fs::write(&path, &file_bytes).unwrap();
    let mut raw_file = RawFile::open(&path).unwrap();

    assert_eq!(raw_file.info, info);
    assert_eq!(info.preview_for(320).unwrap().kind, PreviewKind::PreviewBox);
    assert_eq!(
        info.preview_for(1000).unwrap().kind,
        PreviewKind::FirstTrack
    );
    let from_bytes = render_from_bytes(&info, &file_bytes, 600).unwrap();
    let from_file = raw_file.render(600).unwrap();
    assert_eq!((from_bytes.width, from_bytes.height), (400, 600));
    assert_eq!((from_file.width, from_file.height), (400, 600));
}

#[test]
fn a_cr3_without_exif_still_names_its_camera() {
    let info = RawInfo::from_bytes(
        &SyntheticCr3 {
            with_exif_box: false,
            ..Default::default()
        }
        .build(),
    )
    .unwrap();

    assert_eq!(info.camera.model.as_deref(), Some("Canon EOS R6"));
    assert_eq!(info.capture_time, None);
    assert_eq!(info.pixel_size, Some(TRACK_SIZE));
}

#[test]
fn a_cr3_without_cmt1_names_the_missing_box() {
    let file_bytes = SyntheticCr3 {
        with_camera_box: false,
        ..Default::default()
    }
    .build();

    let failure = RawInfo::from_bytes(&file_bytes).unwrap_err();

    assert!(matches!(failure, Error::MissingBox("CMT1")), "{failure:?}");
    assert_eq!(failure.to_string(), "the CR3 file has no CMT1 box");
}

#[test]
fn a_cr3_without_canon_metadata_names_the_missing_box() {
    let file_bytes = without_box(&SyntheticCr3::default().build(), b"moov");

    let failure = RawInfo::from_bytes(&file_bytes).unwrap_err();

    assert!(matches!(failure, Error::MissingBox("moov")), "{failure:?}");
}

#[test]
fn a_cr3_cut_off_inside_its_metadata_names_the_truncated_box() {
    let intact = SyntheticCr3::default().build();
    let cut_inside_the_movie_box = &intact[..400];

    let failure = RawInfo::from_bytes(cut_inside_the_movie_box).unwrap_err();

    assert!(
        matches!(failure, Error::TruncatedBox("moov")),
        "{failure:?}"
    );
    assert_eq!(failure.to_string(), "the CR3 moov box is cut short");
}

#[test]
fn a_cr3_cut_off_inside_its_image_data_keeps_the_previews_before_the_cut() {
    let intact = SyntheticCr3::default().build();
    let cut_inside_the_media_data = &intact[..intact.len() - 100];

    let info = RawInfo::from_bytes(cut_inside_the_media_data).unwrap();

    assert_eq!(
        kinds_and_sizes(&info),
        [
            (PreviewKind::ThumbnailBox, 160, 120),
            (PreviewKind::PreviewBox, 480, 320),
        ]
    );
}

#[test]
fn reads_only_a_small_part_of_a_large_cr3() {
    let mut file_bytes = SyntheticCr3::default().build();
    file_bytes.extend(iso_box(b"mdat", &vec![0; 4_000_000]));
    let mut reader = CountingReader {
        contents: Cursor::new(file_bytes),
        bytes_read: 0,
    };

    let info = RawInfo::from_reader(&mut reader).unwrap();
    info.preview_for(320).unwrap().read(&mut reader).unwrap();

    assert!(
        reader.bytes_read < 128 * 1024,
        "read {} bytes",
        reader.bytes_read
    );
}

#[test]
fn never_panics_on_a_truncated_or_corrupted_cr3() {
    let cr3 = SyntheticCr3 {
        maker_note_box: Some(maker_note_tiff()),
        ..Default::default()
    };
    let intact = with_xmp_box(cr3.build(), "<xmp:Rating>3</xmp:Rating>");
    for truncated_length in (0..intact.len()).step_by(37) {
        parse_and_render_ignoring_errors(&intact[..truncated_length]);
    }
    let mut random_state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..600 {
        let mut corrupted = intact.clone();
        for _ in 0..8 {
            let position = xorshift_below(&mut random_state, corrupted.len());
            corrupted[position] = xorshift_below(&mut random_state, 256) as u8;
        }
        parse_and_render_ignoring_errors(&corrupted);
    }
}

#[test]
fn reads_focus_from_cmt3_and_opens_the_file_when_that_box_is_damaged() {
    for (maker_note_box, has_focus) in [(maker_note_tiff(), true), (vec![0; 16], false)] {
        let file_bytes = SyntheticCr3 {
            maker_note_box: Some(maker_note_box),
            ..Default::default()
        }
        .build();

        let info = RawInfo::from_bytes(&file_bytes).unwrap();

        assert_eq!(info.focus.is_known(), has_focus);
        assert_eq!(info.previews.len(), 3);
    }
}

#[test]
fn reads_the_color_space_a_canon_camera_notes_in_its_maker_note() {
    for (code, expected) in [(1, CameraColorSpace::Srgb), (2, CameraColorSpace::AdobeRgb)] {
        let mut note = TiffWriter::new(Little);
        let ifd = note.append_ifd(vec![(0x00B4, TagValue::Short(vec![code]))], 0);
        let cr3 = SyntheticCr3 {
            maker_note_box: Some(note.finish(ifd)),
            ..SyntheticCr3::default()
        };

        let info = RawInfo::from_bytes(&cr3.build()).unwrap();

        assert_eq!(info.color_space, Some(expected), "{code}");
    }
}
