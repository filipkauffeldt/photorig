use super::*;

const PRIMARY_SIZE: (u32, u32) = (1200, 800);
const LARGE_SIZE: (u32, u32) = (900, 600);
const MEDIUM_SIZE: (u32, u32) = (600, 400);
const SMALL_SIZE: (u32, u32) = (300, 200);
const BASELINE_PRIMARY_TYPE: u32 = 0x03_0000;
const LARGE_THUMBNAIL_VGA_TYPE: u32 = 0x01_0001;
const LARGE_THUMBNAIL_FULL_HD_TYPE: u32 = 0x01_0002;
const DISPARITY_TYPE: u32 = 0x02_0002;
const UNDEFINED_TYPE: u32 = 0;
const NOT_JPEG_FORMAT: u32 = 0x0100_0000;
const MP_VERSION: u16 = 0xB000;
const NUMBER_OF_IMAGES: u16 = 0xB001;
const MP_ENTRY: u16 = 0xB002;
const MP_ENTRY_BYTES: usize = 16;
const MARKER_AND_LENGTH_BYTES: usize = 4;
const MPF_SIGNATURE: &[u8] = b"MPF\0";
const START_OF_IMAGE_BYTES: usize = 2;

struct EntryFields {
    attributes: u32,
    byte_length: u32,
    offset_from_mpf_header: u32,
}

impl EntryFields {
    fn encode(&self, byte_order: ByteOrder) -> Vec<u8> {
        let word = |value: u32| match byte_order {
            Little => value.to_le_bytes(),
            Big => value.to_be_bytes(),
        };
        [
            word(self.attributes).to_vec(),
            word(self.byte_length).to_vec(),
            word(self.offset_from_mpf_header).to_vec(),
            vec![0; 4],
        ]
        .concat()
    }
}

struct Secondary {
    attributes: u32,
    jpeg: Vec<u8>,
}

fn secondary(attributes: u32, (width, height): (u32, u32)) -> Secondary {
    Secondary {
        attributes,
        jpeg: solid_jpeg(width, height),
    }
}

fn mpf_tiff(byte_order: ByteOrder, entries: &[EntryFields]) -> Vec<u8> {
    let entry_bytes = entries
        .iter()
        .flat_map(|entry| entry.encode(byte_order))
        .collect();
    mpf_tiff_with_tags(
        byte_order,
        vec![
            (NUMBER_OF_IMAGES, TagValue::Long(vec![entries.len() as u32])),
            (MP_ENTRY, TagValue::Undefined(entry_bytes)),
        ],
    )
}

fn mpf_tiff_with_tags(byte_order: ByteOrder, mut tags: Vec<(u16, TagValue)>) -> Vec<u8> {
    tags.push((MP_VERSION, TagValue::Undefined(b"0100".to_vec())));
    let mut writer = TiffWriter::new(byte_order);
    let index_ifd = writer.append_ifd(tags, 0);
    writer.finish(index_ifd)
}

fn jpeg_with_mpf_segment(primary: &[u8], mpf_tiff: &[u8]) -> Vec<u8> {
    let payload = [MPF_SIGNATURE, mpf_tiff].concat();
    let segment_length = u16::try_from(payload.len() + 2).unwrap();
    [
        &primary[..START_OF_IMAGE_BYTES],
        &[0xFF, 0xE2],
        &segment_length.to_be_bytes(),
        &payload,
        &primary[START_OF_IMAGE_BYTES..],
    ]
    .concat()
}

fn mpf_header_position() -> usize {
    START_OF_IMAGE_BYTES + MARKER_AND_LENGTH_BYTES + MPF_SIGNATURE.len()
}

fn file_with(byte_order: ByteOrder, entries: &[EntryFields], appended: &[u8]) -> Vec<u8> {
    let primary = solid_jpeg(PRIMARY_SIZE.0, PRIMARY_SIZE.1);
    let with_segment = jpeg_with_mpf_segment(&primary, &mpf_tiff(byte_order, entries));
    [with_segment, appended.to_vec()].concat()
}

fn file_with_secondaries(byte_order: ByteOrder, secondaries: &[Secondary]) -> Vec<u8> {
    let placeholder_entries: Vec<EntryFields> = (0..=secondaries.len())
        .map(|_| EntryFields {
            attributes: 0,
            byte_length: 0,
            offset_from_mpf_header: 0,
        })
        .collect();
    let primary_length = file_with(byte_order, &placeholder_entries, &[]).len();
    let mut entries = vec![EntryFields {
        attributes: BASELINE_PRIMARY_TYPE,
        byte_length: primary_length as u32,
        offset_from_mpf_header: 0,
    }];
    let mut appended = Vec::new();
    for secondary in secondaries {
        entries.push(EntryFields {
            attributes: secondary.attributes,
            byte_length: secondary.jpeg.len() as u32,
            offset_from_mpf_header: (primary_length + appended.len() - mpf_header_position())
                as u32,
        });
        appended.extend_from_slice(&secondary.jpeg);
    }
    file_with(byte_order, &entries, &appended)
}

fn embedded_preview(file_bytes: &[u8], min_long_edge: u32) -> Option<Preview> {
    jpeg_embedded_preview(&mut Cursor::new(file_bytes), min_long_edge).unwrap()
}

fn three_sizes() -> Vec<Secondary> {
    vec![
        secondary(LARGE_THUMBNAIL_FULL_HD_TYPE, LARGE_SIZE),
        secondary(LARGE_THUMBNAIL_VGA_TYPE, SMALL_SIZE),
        secondary(LARGE_THUMBNAIL_VGA_TYPE, MEDIUM_SIZE),
    ]
}

fn assert_finds_the_secondary_counted_from_the_mpf_header(byte_order: ByteOrder) {
    let thumbnail = solid_jpeg(MEDIUM_SIZE.0, MEDIUM_SIZE.1);
    let file_bytes = file_with_secondaries(
        byte_order,
        &[secondary(LARGE_THUMBNAIL_VGA_TYPE, MEDIUM_SIZE)],
    );

    let preview = embedded_preview(&file_bytes, 500).unwrap();

    assert_eq!(preview.kind, PreviewKind::MultiPictureThumbnail);
    assert_eq!((preview.width, preview.height), MEDIUM_SIZE);
    assert_eq!(preview.slice(&file_bytes).unwrap(), thumbnail);
    assert_eq!(
        preview.read(&mut Cursor::new(&file_bytes)).unwrap(),
        thumbnail
    );
}

#[test]
fn finds_a_little_endian_preview_whose_offset_counts_from_the_mpf_header() {
    assert_finds_the_secondary_counted_from_the_mpf_header(Little);
}

#[test]
fn finds_a_big_endian_preview_whose_offset_counts_from_the_mpf_header() {
    assert_finds_the_secondary_counted_from_the_mpf_header(Big);
}

#[test]
fn picks_the_smallest_preview_covering_the_wanted_edge() {
    let file_bytes = file_with_secondaries(Little, &three_sizes());

    let sizes_found: Vec<(u32, u32)> = [100, 300, 301, 600, 601, 900]
        .into_iter()
        .map(|min_long_edge| embedded_preview(&file_bytes, min_long_edge).unwrap())
        .map(|preview| (preview.width, preview.height))
        .collect();

    assert_eq!(
        sizes_found,
        [
            SMALL_SIZE,
            SMALL_SIZE,
            MEDIUM_SIZE,
            MEDIUM_SIZE,
            LARGE_SIZE,
            LARGE_SIZE
        ]
    );
}

#[test]
fn finds_no_preview_when_none_covers_the_wanted_edge() {
    let file_bytes = file_with_secondaries(Little, &three_sizes());

    assert_eq!(embedded_preview(&file_bytes, 901), None);
}

#[test]
fn finds_no_preview_when_only_the_primary_image_is_listed() {
    let file_bytes = file_with_secondaries(Little, &[]);

    assert_eq!(embedded_preview(&file_bytes, 1), None);
}

#[test]
fn accepts_a_preview_without_a_type_code() {
    let file_bytes = file_with_secondaries(Little, &[secondary(UNDEFINED_TYPE, MEDIUM_SIZE)]);

    assert!(embedded_preview(&file_bytes, 500).is_some());
}

#[test]
fn ignores_secondary_images_that_are_not_large_thumbnails() {
    let file_bytes = file_with_secondaries(
        Little,
        &[
            secondary(BASELINE_PRIMARY_TYPE, MEDIUM_SIZE),
            secondary(DISPARITY_TYPE, MEDIUM_SIZE),
        ],
    );

    assert_eq!(embedded_preview(&file_bytes, 1), None);
}

#[test]
fn ignores_secondary_images_not_stored_as_jpeg() {
    let file_bytes = file_with_secondaries(
        Little,
        &[secondary(
            LARGE_THUMBNAIL_VGA_TYPE | NOT_JPEG_FORMAT,
            MEDIUM_SIZE,
        )],
    );

    assert_eq!(embedded_preview(&file_bytes, 1), None);
}

#[test]
fn ignores_previews_with_another_aspect_ratio_than_the_primary_image() {
    let file_bytes = file_with_secondaries(
        Little,
        &[secondary(LARGE_THUMBNAIL_FULL_HD_TYPE, (960, 540))],
    );

    assert_eq!(embedded_preview(&file_bytes, 1), None);
}

#[test]
fn ignores_previews_as_large_as_the_primary_image() {
    let file_bytes = file_with_secondaries(
        Little,
        &[secondary(LARGE_THUMBNAIL_FULL_HD_TYPE, PRIMARY_SIZE)],
    );

    assert_eq!(embedded_preview(&file_bytes, 1), None);
}

#[test]
fn skips_a_damaged_preview_and_still_finds_the_next_one() {
    let thumbnail = solid_jpeg(MEDIUM_SIZE.0, MEDIUM_SIZE.1);
    let entries = [
        EntryFields {
            attributes: LARGE_THUMBNAIL_VGA_TYPE,
            byte_length: 1 << 20,
            offset_from_mpf_header: 1 << 28,
        },
        EntryFields {
            attributes: LARGE_THUMBNAIL_VGA_TYPE,
            byte_length: thumbnail.len() as u32,
            offset_from_mpf_header: 0,
        },
    ];
    let appended_position = file_with(Little, &entries, &[]).len();
    let entries = [
        EntryFields {
            offset_from_mpf_header: 1 << 28,
            ..entries[0]
        },
        EntryFields {
            offset_from_mpf_header: (appended_position - mpf_header_position()) as u32,
            ..entries[1]
        },
    ];

    let file_bytes = file_with(Little, &entries, &thumbnail);

    let preview = embedded_preview(&file_bytes, 500).unwrap();
    assert_eq!(preview.slice(&file_bytes).unwrap(), thumbnail);
}

#[test]
fn finds_no_preview_when_the_offset_lies_past_the_end_of_the_file() {
    let entries = [EntryFields {
        attributes: LARGE_THUMBNAIL_VGA_TYPE,
        byte_length: 1000,
        offset_from_mpf_header: u32::MAX,
    }];

    assert_eq!(embedded_preview(&file_with(Little, &entries, &[]), 1), None);
}

#[test]
fn finds_no_preview_when_the_length_runs_past_the_end_of_the_file() {
    let thumbnail = solid_jpeg(MEDIUM_SIZE.0, MEDIUM_SIZE.1);
    let primary_length = file_with(Little, &[], &[]).len() + MP_ENTRY_BYTES;
    let entries = [EntryFields {
        attributes: LARGE_THUMBNAIL_VGA_TYPE,
        byte_length: u32::MAX,
        offset_from_mpf_header: (primary_length - mpf_header_position()) as u32,
    }];

    assert_eq!(
        embedded_preview(&file_with(Little, &entries, &thumbnail), 1),
        None
    );
}

#[test]
fn finds_no_preview_when_the_entry_table_claims_an_implausible_size() {
    let tiff = mpf_tiff_with_tags(
        Little,
        vec![(
            MP_ENTRY,
            TagValue::Stored {
                value_type: 7,
                count: u32::MAX,
                offset: 8,
            },
        )],
    );
    let file_bytes = jpeg_with_mpf_segment(&solid_jpeg(PRIMARY_SIZE.0, PRIMARY_SIZE.1), &tiff);

    assert_eq!(embedded_preview(&file_bytes, 1), None);
}

#[test]
fn finds_no_preview_when_an_entry_points_at_something_that_is_not_a_jpeg() {
    let garbage = vec![0x55; 4096];
    let entries = [EntryFields {
        attributes: LARGE_THUMBNAIL_VGA_TYPE,
        byte_length: garbage.len() as u32,
        offset_from_mpf_header: 0,
    }];
    let appended_position = file_with(Little, &entries, &[]).len();
    let entries = [EntryFields {
        offset_from_mpf_header: (appended_position - mpf_header_position()) as u32,
        ..entries[0]
    }];

    assert_eq!(
        embedded_preview(&file_with(Little, &entries, &garbage), 1),
        None
    );
}

#[test]
fn finds_no_preview_in_a_jpeg_without_an_mpf_segment() {
    let plain_jpeg = solid_jpeg(PRIMARY_SIZE.0, PRIMARY_SIZE.1);

    assert_eq!(embedded_preview(&plain_jpeg, 1), None);
}

#[test]
fn finds_no_preview_in_bytes_that_are_not_a_jpeg() {
    assert_eq!(embedded_preview(b"not a picture", 1), None);
    assert_eq!(embedded_preview(&[], 1), None);
}

#[test]
fn finds_no_preview_when_the_mpf_header_is_cut_short() {
    let file_bytes = file_with_secondaries(Little, &three_sizes());
    let cut_inside_the_header = &file_bytes[..mpf_header_position() + 3];

    assert_eq!(embedded_preview(cut_inside_the_header, 1), None);
}

#[test]
fn finds_the_preview_behind_app2_segments_too_short_to_hold_a_signature() {
    let file_bytes =
        file_with_secondaries(Little, &[secondary(LARGE_THUMBNAIL_VGA_TYPE, MEDIUM_SIZE)]);
    let empty_segment = [0xFF, 0xE2, 0x00, 0x02];
    let three_byte_segment = [0xFF, 0xE2, 0x00, 0x05, b'M', b'P', b'F'];
    let with_short_segments = [
        &file_bytes[..START_OF_IMAGE_BYTES],
        &empty_segment[..],
        &three_byte_segment[..],
        &file_bytes[START_OF_IMAGE_BYTES..],
    ]
    .concat();

    let preview = embedded_preview(&with_short_segments, 500).unwrap();

    assert_eq!((preview.width, preview.height), MEDIUM_SIZE);
}
