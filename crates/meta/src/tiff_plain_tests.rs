use crate::embedded_metadata::read_held_blocks;
use std::fs;
use std::io::Cursor;
use std::ops::Range;
use std::path::{Path, PathBuf};

use photorig_core::{MetadataFields, Orientation, Rating};

use super::*;
use crate::capture_time::{Endian, shift_capture_time, undo_capture_time_shift, xmp_capture_time};
use crate::crop::{Crop, CropStatement};
use crate::iim::{decode_iim, encode_iim};
use crate::photo::{read_photo_metadata, write_metadata_change, write_photo_metadata};
use crate::psir::{IIM_RESOURCE, IPTC_DIGEST_RESOURCE, XMP_RESOURCE, resource_spans};
use crate::tiff::tests::{long, packet, short, tiff_holding, xorshift_below};
use crate::tiff::{IPTC_TAG, XMP_TAG, writable_first_directory};

const BYTE: u16 = 1;
const ASCII: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const UNDEFINED: u16 = 7;

const WIDTH: u16 = 0x0100;
const STRIP_OFFSETS: u16 = 0x0111;
const STRIP_BYTE_COUNTS: u16 = 0x0117;
const ICC_PROFILE: u16 = 0x8773;
const PATHS_RESOURCE: u16 = 2000;

const PIXELS: &[u8] = b"the pixels of the first page, which nothing may touch";
const PROFILE: &[u8] = b"an ICC profile, byte for byte";
const OLD_CAPTION: &str = "Old caption from the scanner";

fn resources(held: &[(u16, &[u8])]) -> Vec<u8> {
    let mut block = Vec::new();
    for (id, data) in held {
        block.extend(b"8BIM");
        block.extend(id.to_be_bytes());
        block.extend([0, 0]);
        block.extend((data.len() as u32).to_be_bytes());
        block.extend_from_slice(data);
        block.resize(block.len().next_multiple_of(2), 0);
    }
    block
}

fn resource(block: &[u8], id: u16) -> Option<Vec<u8>> {
    let (spans, _) = resource_spans(block).unwrap();
    let held = spans.iter().find(|span| span.id == id)?;
    Some(block[held.data.clone()].to_vec())
}

fn old_fields() -> MetadataFields {
    MetadataFields {
        description: Some(OLD_CAPTION.to_owned()),
        creator: Some("Old Photographer".to_owned()),
        copyright_notice: Some("Old Agency".to_owned()),
        city: Some("Lund".to_owned()),
        ..MetadataFields::default()
    }
}

fn old_packet() -> String {
    crate::xmp::packet_for(&PhotoMetadata {
        fields: old_fields(),
        ..PhotoMetadata::default()
    })
}

fn text(value: &str) -> Vec<u8> {
    format!("{value}\0").into_bytes()
}

// A page of pixels, a profile and every place a TIFF says its caption, as Photoshop saves one.
fn captioned_tiff(byte_order: Endian) -> Vec<u8> {
    let xmp = old_packet().into_bytes();
    let mut iim = encode_iim(&old_fields());
    iim.resize(iim.len().next_multiple_of(4), 0);
    let photoshop = resources(&[
        (IPTC_DIGEST_RESOURCE, &[7; 16]),
        (IIM_RESOURCE, &iim),
        (PATHS_RESOURCE, b"a clipping path"),
        (XMP_RESOURCE, &xmp),
    ]);
    with_pixels(
        byte_order,
        &[
            (0x010E, ASCII, text(OLD_CAPTION)),
            (0x013B, ASCII, text("Old Photographer")),
            (XMP_TAG, BYTE, xmp.clone()),
            (0x8298, ASCII, text("Old Agency")),
            (IPTC_TAG, LONG, iim.clone()),
            (0x8649, BYTE, photoshop),
            (ICC_PROFILE, UNDEFINED, PROFILE.to_vec()),
        ],
    )
}

// `others` in tag order, all of them above the strip tags or below them.
fn with_pixels(byte_order: Endian, others: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
    let mut entries = vec![
        (WIDTH, SHORT, short(byte_order, 9)),
        (STRIP_OFFSETS, LONG, long(byte_order, 0)),
        (
            STRIP_BYTE_COUNTS,
            LONG,
            long(byte_order, PIXELS.len() as u32),
        ),
    ];
    entries.extend_from_slice(others);
    entries.sort_by_key(|entry| entry.0);
    let strip_offsets = entries
        .iter()
        .position(|entry| entry.0 == STRIP_OFFSETS)
        .unwrap();
    let mut file = tiff_holding(byte_order, &entries);
    let value_position = 8 + 2 + strip_offsets * 12 + 8;
    let pixels_start = long(byte_order, file.len() as u32);
    file[value_position..value_position + 4].copy_from_slice(&pixels_start);
    file.extend(PIXELS);
    file
}

fn value_ranges(file: &[u8], tags: &[u16]) -> Vec<Range<usize>> {
    let directory = writable_first_directory(&mut Cursor::new(file)).unwrap();
    tags.iter()
        .filter_map(|&tag| directory.entry(tag))
        .filter_map(|entry| crate::tiff::value_range(directory.byte_order, entry))
        .map(|range| range.start as usize..range.end as usize)
        .collect()
}

fn saved_as(name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    fs::write(&path, bytes).unwrap();
    (folder, path)
}

fn sidecar_beside(tiff: &Path) -> PathBuf {
    tiff.with_extension("tif.xmp")
}

fn edit(path: &Path, change_it: impl FnOnce(&mut PhotoMetadata)) {
    let before = read_photo_metadata(path).unwrap();
    let mut after = before.clone();
    change_it(&mut after);
    write_metadata_change(path, &MetadataChange::between(&before, &after)).unwrap();
}

fn holds(file: &[u8], needle: &str) -> bool {
    file.windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn a_save_goes_into_a_tiff_and_leaves_every_other_byte_of_it() {
    for byte_order in [Endian::Little, Endian::Big] {
        let original = captioned_tiff(byte_order);
        let (_folder, path) = saved_as("shot.tif", &original);

        edit(&path, |shown| {
            shown.fields.description = Some("Curtain call".to_owned());
            shown.fields.keywords = vec!["opera".to_owned()];
            shown.set_rating(Rating::new(4).unwrap());
            shown.orientation = Some(Orientation::Rotate90);
        });

        let saved = fs::read(&path).unwrap();
        let replaced = value_ranges(&original, &[0x010E, XMP_TAG, IPTC_TAG, 0x8649]);
        for (position, (before, after)) in original.iter().zip(&saved).enumerate().skip(8) {
            let is_zeroed = *after == 0 && replaced.iter().any(|range| range.contains(&position));
            assert!(before == after || is_zeroed, "byte {position} changed");
        }
        let read = read_photo_metadata(&path).unwrap();
        assert_eq!(read.fields.description.as_deref(), Some("Curtain call"));
        assert_eq!(read.fields.keywords, ["opera"]);
        assert_eq!(read.fields.city.as_deref(), Some("Lund"));
        assert_eq!(read.rating, Rating::new(4).unwrap());
        assert_eq!(read.orientation, Some(Orientation::Rotate90));
        assert!(!sidecar_beside(&path).exists());

        let blocks = read_held_blocks(&path).unwrap();
        let iim = decode_iim(blocks.iim_block.as_deref().unwrap()).unwrap();
        assert_eq!(iim.description.as_deref(), Some("Curtain call"));
        assert_eq!(blocks.repeats[&0x010E], Some(text("Curtain call")));
        assert_eq!(blocks.repeats[&0x013B], Some(text("Old Photographer")));
        let photoshop = blocks.repeats[&0x8649].clone().unwrap();
        assert_eq!(resource(&photoshop, XMP_RESOURCE), blocks.xmp_packet);
        assert_eq!(
            decode_iim(&resource(&photoshop, IIM_RESOURCE).unwrap()).unwrap(),
            iim
        );
        assert_eq!(resource(&photoshop, IPTC_DIGEST_RESOURCE), None);
        assert_eq!(
            resource(&photoshop, PATHS_RESOURCE).as_deref(),
            Some(&b"a clipping path"[..])
        );
    }
}

#[test]
fn a_cleared_caption_is_gone_from_every_place_the_tiff_said_it() {
    let (_folder, path) = saved_as("shot.tif", &captioned_tiff(Endian::Little));

    edit(&path, |shown| {
        shown.fields.description = None;
        shown.fields.creator = None;
        shown.fields.copyright_notice = None;
    });

    let saved = fs::read(&path).unwrap();
    for gone in [OLD_CAPTION, "Old Photographer", "Old Agency"] {
        assert!(!holds(&saved, gone), "{gone} is still in the file");
    }
    let blocks = read_held_blocks(&path).unwrap();
    assert_eq!(blocks.repeats.keys().copied().collect::<Vec<_>>(), [0x8649]);
    assert_eq!(read_photo_metadata(&path).unwrap().fields.description, None);
}

#[test]
fn a_bare_tiff_is_given_xmp_and_iptc_but_no_exif_text() {
    let (_folder, path) = saved_as("shot.tif", &with_pixels(Endian::Big, &[]));
    let beside = packet(
        "<photoshop:Headline>Kept beside</photoshop:Headline><photoshop:City>Old town</photoshop:City>",
    );
    fs::write(sidecar_beside(&path), &beside).unwrap();
    let crop = Crop {
        left: 0.1,
        top: 0.1,
        right: 0.9,
        bottom: 0.9,
        angle_degrees: 0.0,
    };

    edit(&path, |shown| {
        shown.fields.description = Some("Curtain call".to_owned());
        shown.fields.city = Some("Malmö".to_owned());
        shown.crop = CropStatement::Cropped(crop);
    });

    let blocks = read_held_blocks(&path).unwrap();
    assert!(blocks.repeats.is_empty());
    let iim = decode_iim(blocks.iim_block.as_deref().unwrap()).unwrap();
    assert_eq!(iim.city.as_deref(), Some("Malmö"));
    let sidecar = fs::read_to_string(sidecar_beside(&path)).unwrap();
    assert!(sidecar.contains("Kept beside"));
    assert!(!sidecar.contains("Old town"));
    let read = read_photo_metadata(&path).unwrap();
    assert_eq!(read.fields.headline.as_deref(), Some("Kept beside"));
    assert_eq!(read.fields.city.as_deref(), Some("Malmö"));
    assert_eq!(read.crop, CropStatement::Cropped(crop));
}

#[test]
fn a_tiff_states_a_crop_only_beside_it_and_writing_all_its_metadata_leaves_that_one() {
    let cropped = packet(
        "<crs:HasCrop>True</crs:HasCrop><crs:CropLeft>0.1</crs:CropLeft><crs:CropTop>0.1</crs:CropTop><crs:CropRight>0.9</crs:CropRight><crs:CropBottom>0.9</crs:CropBottom>",
    );
    let inside = (XMP_TAG, BYTE, cropped.clone().into_bytes());
    let (_folder, path) = saved_as("shot.tif", &with_pixels(Endian::Little, &[inside]));
    let stated_inside = read_photo_metadata(&path).unwrap().crop;
    fs::write(sidecar_beside(&path), &cropped).unwrap();
    let stated_beside = read_photo_metadata(&path).unwrap().crop;
    let mut whole = PhotoMetadata::default();
    whole.set_rating(Rating::new(2).unwrap());

    write_photo_metadata(&path, &whole).unwrap();

    assert_eq!(stated_inside, CropStatement::Unstated);
    assert!(matches!(stated_beside, CropStatement::Cropped(_)));
    assert_eq!(read_photo_metadata(&path).unwrap().crop, stated_beside);
}

#[test]
fn a_tag_is_added_in_its_place_without_moving_the_entries_a_tiff_has() {
    let unordered = [
        (0x0131, ASCII, text("Scanner")),
        (0x0000, 0, Vec::new()),
        (0x0140, SHORT, short(Endian::Little, 1)),
    ];
    let mut file = tiff_holding(Endian::Little, &unordered);
    file.resize(file.len() + 2, 0);
    let (_folder, path) = saved_as("shot.tif", &file);

    edit(&path, |shown| shown.set_rating(Rating::new(2).unwrap()));

    let saved = fs::read(&path).unwrap();
    let directory = writable_first_directory(&mut Cursor::new(&saved)).unwrap();
    let tags: Vec<u16> = directory
        .entries
        .iter()
        .filter_map(|entry| crate::tiff::tag_of(directory.byte_order, entry))
        .collect();
    assert_eq!(tags, [0x0131, 0x0000, 0x0140, XMP_TAG]);
}

#[test]
fn a_program_s_record_in_image_description_is_not_replaced() {
    let record = text("ImageJ=1.54\nimages=12\nslices=12");
    let original = with_pixels(Endian::Little, &[(0x010E, ASCII, record.clone())]);
    let (_folder, path) = saved_as("stack.tif", &original);

    edit(&path, |shown| {
        shown.fields.description = Some("Cell division".to_owned());
    });

    let blocks = read_held_blocks(&path).unwrap();
    assert_eq!(blocks.repeats[&0x010E], Some(record));
    assert_eq!(
        read_photo_metadata(&path)
            .unwrap()
            .fields
            .description
            .as_deref(),
        Some("Cell division")
    );
}

fn big_tiff() -> Vec<u8> {
    let mut file = b"II".to_vec();
    file.extend([43, 0, 8, 0, 0, 0]);
    file.extend([0; 16]);
    file
}

fn cut_short() -> Vec<u8> {
    let mut file = captioned_tiff(Endian::Little);
    file.truncate(file.len() - 1);
    file
}

fn with_broken_resources() -> Vec<u8> {
    with_pixels(
        Endian::Little,
        &[(0x8649, BYTE, b"not a resource block".to_vec())],
    )
}

fn whose_pages_lead_back_to_the_first() -> Vec<u8> {
    let mut file = with_pixels(Endian::Little, &[]);
    let next_directory = 8 + 2 + 3 * 12;
    file[next_directory..next_directory + 4].copy_from_slice(&long(Endian::Little, 8));
    file
}

fn with_the_packet_listed_twice() -> Vec<u8> {
    let twice = (XMP_TAG, BYTE, old_packet().into_bytes());
    with_pixels(Endian::Little, &[twice.clone(), twice])
}

#[test]
fn a_tiff_that_cannot_be_rewritten_is_left_as_it_was_and_the_sidecar_takes_the_change() {
    let cases = [
        ("BigTIFF", big_tiff()),
        ("cut short", cut_short()),
        ("broken resources", with_broken_resources()),
        ("packet listed twice", with_the_packet_listed_twice()),
        ("pages in a loop", whose_pages_lead_back_to_the_first()),
    ];
    for (name, original) in cases {
        let (_folder, path) = saved_as("shot.tif", &original);

        edit(&path, |shown| {
            shown.fields.description = Some("Curtain call".to_owned());
        });

        assert_eq!(fs::read(&path).unwrap(), original, "{name}");
        let read = read_photo_metadata(&path).unwrap();
        assert_eq!(
            read.fields.description.as_deref(),
            Some("Curtain call"),
            "{name}"
        );
    }
}

fn make_read_only(path: &Path) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn a_value_removed_from_a_read_only_tiff_is_stated_empty_beside_it() {
    let original = captioned_tiff(Endian::Little);
    let (_folder, path) = saved_as("shot.tif", &original);
    edit(&path, |shown| shown.set_rating(Rating::new(5).unwrap()));
    let rated = fs::read(&path).unwrap();
    make_read_only(&path);

    edit(&path, |shown| {
        shown.fields.description = None;
        shown.fields.city = None;
        shown.set_rating(Rating::default());
    });

    assert_eq!(fs::read(&path).unwrap(), rated);
    let read = read_photo_metadata(&path).unwrap();
    assert_eq!(read.fields.description, None);
    assert_eq!(read.fields.city, None);
    assert_eq!(read.rating, Rating::default());
    assert_eq!(read.fields.creator.as_deref(), Some("Old Photographer"));
}

#[test]
fn undoing_a_capture_time_shift_leaves_a_tiff_and_its_folder_as_they_were_stated() {
    for is_read_only in [false, true] {
        let (_folder, path) = saved_as("shot.tif", &captioned_tiff(Endian::Little));
        if is_read_only {
            make_read_only(&path);
        }
        let taken = "2026-03-01T10:00:00".parse().unwrap();

        let shift = shift_capture_time(&path, taken, 3600).unwrap().unwrap();

        assert_eq!(xmp_capture_time(&path), Some(shift.after), "{is_read_only}");
        assert_eq!(sidecar_beside(&path).exists(), is_read_only);
        undo_capture_time_shift(&path, &shift).unwrap();
        assert!(!sidecar_beside(&path).exists(), "{is_read_only}");
    }
}

#[test]
fn a_copy_of_a_tiff_that_cannot_be_rewritten_gets_its_metadata_beside_it() {
    let copy = copy_with_metadata_inside(Path::new("shot.TIF"), &big_tiff(), None, |mut shown| {
        shown.fields.description = Some("Curtain call".to_owned());
        shown
    })
    .unwrap();

    assert_eq!(copy.file, None);
    assert!(holds(&copy.card_sidecar.unwrap(), "Curtain call"));
}

#[test]
fn never_panics_on_a_truncated_or_corrupted_tiff() {
    let mut random_state = 0x9E37_79B9_7F4A_7C15u64;
    let save = |file: &[u8]| {
        let _ = copy_with_metadata_inside(Path::new("shot.tif"), file, None, |mut shown| {
            shown.fields.description = Some("Curtain call".to_owned());
            shown.fields.creator = None;
            shown.orientation = Some(Orientation::Rotate180);
            shown
        });
    };
    for byte_order in [Endian::Little, Endian::Big] {
        let intact = captioned_tiff(byte_order);
        for truncated_length in 0..intact.len() {
            save(&intact[..truncated_length]);
        }
        for _ in 0..2000 {
            let mut corrupted = intact.clone();
            for _ in 0..4 {
                let position = xorshift_below(&mut random_state, corrupted.len());
                corrupted[position] = xorshift_below(&mut random_state, 256) as u8;
            }
            save(&corrupted);
        }
    }
}
