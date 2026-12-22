use super::*;

const MAKE: u16 = 0x010F;
const RAF_MAGIC: &[u8] = b"FUJIFILMCCD-RAW ";
const HEADER_BYTES: usize = 148;
const JPEG_OFFSET_POSITION: usize = 84;
const JPEG_LENGTH_POSITION: usize = 88;
const DIRECTORY_OFFSET_POSITION: usize = 92;
const DIRECTORY_LENGTH_POSITION: usize = 96;
const CROPPED_SIZE_TAG: u16 = 0x0111;
const FULL_RAW_SIZE_TAG: u16 = 0x0100;
const CROPPED_SIZE: (u16, u16) = (6240, 4160);
const RAW_DATA_BYTES: usize = 4 << 20;
const ROTATED_RIGHT: u16 = 8;

fn camera_exif_tiff(extra_exif_tags: Vec<(u16, TagValue)>) -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let thumbnail = solid_jpeg(160, 120);
    let thumbnail_offset = writer.append(&thumbnail);
    let thumbnail_ifd = writer.append_ifd(jpeg_tags(thumbnail_offset, &thumbnail), 0);
    let mut exif_tags = vec![
        (
            tag::DATE_TIME_ORIGINAL,
            TagValue::Ascii("2026:10:03 18:13:16"),
        ),
        (tag::EXPOSURE_TIME, TagValue::Rational(vec![(1, 250)])),
        (tag::PIXEL_X_DIMENSION, TagValue::Short(vec![1200])),
        (tag::PIXEL_Y_DIMENSION, TagValue::Short(vec![800])),
    ];
    exif_tags.extend(extra_exif_tags);
    let exif_ifd = writer.append_ifd(exif_tags, 0);
    let main_ifd = writer.append_ifd(
        vec![
            (MAKE, TagValue::Ascii("FUJIFILM")),
            (tag::MODEL, TagValue::Ascii("X-T5")),
            (tag::ORIENTATION, TagValue::Short(vec![ROTATED_RIGHT])),
            (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
        ],
        thumbnail_ifd,
    );
    writer.finish(main_ifd)
}

fn camera_jpeg() -> Vec<u8> {
    with_exif_segment(
        &solid_jpeg(FULL_SIZE.0, FULL_SIZE.1),
        &camera_exif_tiff(Vec::new()),
    )
}

// The XMP segment goes in first so that the Exif one lands ahead of it, as cameras order them.
pub(super) fn raf_with_xmp_segment(packet: &str) -> Vec<u8> {
    let payload = [
        b"http://ns.adobe.com/xap/1.0/\0".as_slice(),
        packet.as_bytes(),
    ]
    .concat();
    let jpeg = with_app1_segment(&solid_jpeg(FULL_SIZE.0, FULL_SIZE.1), &payload);
    raf_holding(
        &with_exif_segment(&jpeg, &camera_exif_tiff(Vec::new())),
        &tag_directory(),
    )
}

pub(super) fn raf_with_maker_note_rating(stars: u32) -> Vec<u8> {
    let mut note = TiffWriter::with_prefix(Little, b"FUJIFILM\x0c\0\0\0");
    note.append_ifd(vec![(0x1431, TagValue::Long(vec![stars]))], 0);
    let maker_note = vec![(tag::MAKER_NOTE, TagValue::Undefined(note.into_bytes()))];
    let jpeg = with_exif_segment(
        &solid_jpeg(FULL_SIZE.0, FULL_SIZE.1),
        &camera_exif_tiff(maker_note),
    );
    raf_holding(&jpeg, &tag_directory())
}

fn directory_entry(tag: u16, value: (u16, u16)) -> Vec<u8> {
    let (width, height) = value;
    [tag, 4, height, width]
        .iter()
        .flat_map(|field| field.to_be_bytes())
        .collect()
}

fn directory_of(entries: &[Vec<u8>]) -> Vec<u8> {
    [&(entries.len() as u32).to_be_bytes()[..], &entries.concat()].concat()
}

fn tag_directory() -> Vec<u8> {
    directory_of(&[
        directory_entry(FULL_RAW_SIZE_TAG, (6384, 4182)),
        directory_entry(CROPPED_SIZE_TAG, CROPPED_SIZE),
    ])
}

fn set_header_field(raf: &mut [u8], position: usize, value: u32) {
    raf[position..position + 4].copy_from_slice(&value.to_be_bytes());
}

fn raf_holding(jpeg: &[u8], directory: &[u8]) -> Vec<u8> {
    let mut raf = vec![0; HEADER_BYTES];
    raf[..RAF_MAGIC.len()].copy_from_slice(RAF_MAGIC);
    let directory_offset = HEADER_BYTES + jpeg.len();
    for (position, value) in [
        (JPEG_OFFSET_POSITION, HEADER_BYTES),
        (JPEG_LENGTH_POSITION, jpeg.len()),
        (DIRECTORY_OFFSET_POSITION, directory_offset),
        (DIRECTORY_LENGTH_POSITION, directory.len()),
    ] {
        set_header_field(&mut raf, position, value as u32);
    }
    raf.extend_from_slice(jpeg);
    raf.extend_from_slice(directory);
    raf.resize(raf.len() + RAW_DATA_BYTES, 0x5A);
    raf
}

fn camera_raf() -> Vec<u8> {
    raf_holding(&camera_jpeg(), &tag_directory())
}

fn preview_sizes(info: &RawInfo) -> Vec<(PreviewKind, u32, u32)> {
    info.previews
        .iter()
        .map(|preview| (preview.kind, preview.width, preview.height))
        .collect()
}

const THUMBNAIL: (PreviewKind, u32, u32) = (PreviewKind::ChainedIfdThumbnail, 160, 120);
const FULL_JPEG: (PreviewKind, u32, u32) = (PreviewKind::RafHeaderJpeg, FULL_SIZE.0, FULL_SIZE.1);

fn cropped_pixel_size() -> Option<(u32, u32)> {
    Some((u32::from(CROPPED_SIZE.0), u32::from(CROPPED_SIZE.1)))
}

#[test]
fn reads_a_raf_through_its_embedded_jpeg_and_tag_directory() {
    let raf = camera_raf();

    let info = RawInfo::from_bytes(&raf).unwrap();

    assert_eq!(info.camera_make.as_deref(), Some("FUJIFILM"));
    assert_eq!(info.camera.model.as_deref(), Some("X-T5"));
    assert_eq!(
        info.capture_time,
        Some(capture_time_on_fixture_day(18, 13, 16, 0))
    );
    assert_eq!(info.shooting.shutter_text().as_deref(), Some("1/250"));
    assert_eq!(info.orientation, Orientation::Rotate270);
    assert_eq!(info.pixel_size, cropped_pixel_size());
    assert_eq!(preview_sizes(&info), [THUMBNAIL, FULL_JPEG]);
    for preview in &info.previews {
        assert_eq!(preview.slice(&raf).unwrap()[..2], [0xFF, 0xD8]);
    }
    assert_eq!(RawInfo::from_reader(&mut Cursor::new(&raf)).unwrap(), info);
}

struct CountingReader {
    file: Cursor<Vec<u8>>,
    bytes_read: usize,
}

impl std::io::Read for CountingReader {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        let read_length = self.file.read(destination)?;
        self.bytes_read += read_length;
        Ok(read_length)
    }
}

impl std::io::Seek for CountingReader {
    fn seek(&mut self, target: std::io::SeekFrom) -> std::io::Result<u64> {
        self.file.seek(target)
    }
}

#[test]
fn opens_a_raf_without_reading_its_raw_data() {
    let mut reader = CountingReader {
        file: Cursor::new(camera_raf()),
        bytes_read: 0,
    };

    RawInfo::from_reader(&mut reader).unwrap();

    assert!(reader.bytes_read < 128 << 10, "{}", reader.bytes_read);
}

#[test]
fn keeps_the_directory_size_when_the_jpeg_starts_past_the_end() {
    let mut raf = camera_raf();
    set_header_field(&mut raf, JPEG_OFFSET_POSITION, u32::MAX);

    let info = RawInfo::from_bytes(&raf).unwrap();

    assert!(info.previews.is_empty());
    assert_eq!(info.camera.model, None);
    assert_eq!(info.pixel_size, cropped_pixel_size());
}

#[test]
fn keeps_the_thumbnail_and_exif_when_the_jpeg_length_runs_past_the_end() {
    let mut raf = camera_raf();
    set_header_field(&mut raf, JPEG_LENGTH_POSITION, u32::MAX);

    let info = RawInfo::from_bytes(&raf).unwrap();

    assert_eq!(preview_sizes(&info), [THUMBNAIL]);
    assert_eq!(info.camera.model.as_deref(), Some("X-T5"));
    assert_eq!(info.pixel_size, cropped_pixel_size());
}

#[test]
fn reads_no_picture_from_a_jpeg_of_zero_length() {
    let mut raf = camera_raf();
    set_header_field(&mut raf, JPEG_LENGTH_POSITION, 0);

    let info = RawInfo::from_bytes(&raf).unwrap();

    assert!(info.previews.is_empty());
    assert_eq!(info.camera.model, None);
}

#[test]
fn falls_back_to_the_jpeg_size_when_the_directory_is_damaged() {
    let directory = tag_directory();
    let cut_inside_the_cropped_size = &directory[..directory.len() - 1];
    let mut past_the_end = camera_raf();
    set_header_field(&mut past_the_end, DIRECTORY_OFFSET_POSITION, u32::MAX);
    let mut empty = camera_raf();
    set_header_field(&mut empty, DIRECTORY_LENGTH_POSITION, 0);
    let zero_sized = directory_of(&[directory_entry(CROPPED_SIZE_TAG, (0, 0))]);
    for raf in [
        raf_holding(&camera_jpeg(), cut_inside_the_cropped_size),
        raf_holding(&camera_jpeg(), &zero_sized),
        past_the_end,
        empty,
    ] {
        let info = RawInfo::from_bytes(&raf).unwrap();

        assert_eq!(info.pixel_size, Some(FULL_SIZE));
        assert_eq!(preview_sizes(&info), [THUMBNAIL, FULL_JPEG]);
    }
}

#[test]
fn walks_only_the_entries_a_directory_really_holds_when_it_claims_four_billion() {
    let mut directory = tag_directory();
    directory[..4].copy_from_slice(&u32::MAX.to_be_bytes());
    let without_the_size = [&u32::MAX.to_be_bytes()[..], &[0; 8]].concat();

    let found = RawInfo::from_bytes(&raf_holding(&camera_jpeg(), &directory)).unwrap();
    let absent = RawInfo::from_bytes(&raf_holding(&camera_jpeg(), &without_the_size)).unwrap();

    assert_eq!(found.pixel_size, cropped_pixel_size());
    assert_eq!(absent.pixel_size, Some(FULL_SIZE));
}

#[test]
fn shows_a_jpeg_that_carries_no_exif() {
    let raf = raf_holding(&solid_jpeg(FULL_SIZE.0, FULL_SIZE.1), &tag_directory());

    let info = RawInfo::from_bytes(&raf).unwrap();

    assert_eq!(preview_sizes(&info), [FULL_JPEG]);
    assert_eq!(info.capture_time, None);
    assert_eq!(info.orientation, Orientation::Normal);
    assert_eq!(info.pixel_size, cropped_pixel_size());
}

#[test]
fn rejects_a_file_named_raf_that_does_not_start_like_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("DSCF0001.RAF");
    let mut wrong_magic = camera_raf();
    wrong_magic[0] = b'X';
    for file_bytes in [wrong_magic, camera_jpeg(), b"FUJIFILMCCD-RAW ".to_vec()] {
        std::fs::write(&path, file_bytes).unwrap();

        assert!(RawFile::open(&path).is_err());
    }
}

#[test]
fn never_panics_on_a_truncated_or_corrupted_raf() {
    let mut random_state = 0x2545_F491_4F6C_DD1Du64;
    for mut intact in [
        raf_with_xmp_segment("<xmp:Rating>3</xmp:Rating>"),
        raf_with_maker_note_rating(3),
    ] {
        intact.truncate(intact.len() - RAW_DATA_BYTES);
        for truncated_length in (0..intact.len()).step_by(14) {
            parse_and_render_ignoring_errors(&intact[..truncated_length]);
        }
        for _ in 0..1000 {
            let mut corrupted = intact.clone();
            for _ in 0..8 {
                let position = xorshift_below(&mut random_state, corrupted.len());
                corrupted[position] = xorshift_below(&mut random_state, 256) as u8;
            }
            parse_and_render_ignoring_errors(&corrupted);
        }
    }
}

fn pixel_size_of_raf(jpeg_size: (u32, u32), directory_size: (u16, u16)) -> Option<(u32, u32)> {
    let raf = raf_holding(
        &solid_jpeg(jpeg_size.0, jpeg_size.1),
        &directory_of(&[directory_entry(CROPPED_SIZE_TAG, directory_size)]),
    );
    RawInfo::from_bytes(&raf).unwrap().pixel_size
}

#[test]
fn narrows_a_three_by_two_directory_size_to_the_sixteen_by_nine_jpeg() {
    assert_eq!(
        pixel_size_of_raf((1280, 720), (6240, 4160)),
        Some((6240, 3510))
    );
}

#[test]
fn narrows_a_three_by_two_directory_size_to_the_square_jpeg() {
    assert_eq!(
        pixel_size_of_raf((720, 720), (6240, 4160)),
        Some((4160, 4160))
    );
}

#[test]
fn keeps_a_directory_size_that_already_has_the_jpegs_proportions_up_to_rounding() {
    assert_eq!(
        pixel_size_of_raf((1280, 720), (6240, 3512)),
        Some((6240, 3512))
    );
}
