use std::fs::{self, File};
use std::ops::Range;
use std::path::{Path, PathBuf};

use photorig_core::{ColorLabel, MetadataFields, Orientation, Rating};

use super::*;
use crate::atomic_replace::refuse_a_disk_too_full;
use crate::capture_time::Endian;
use crate::embedded_metadata::{
    EmbeddedEdit, read_held_blocks, save_into_file_overwriting_through,
};
use crate::iim::{decode_iim, encode_iim};
use crate::photo::{read_photo_metadata, write_metadata_change};
use crate::psir::{IPTC_DIGEST_RESOURCE, resource_spans};
use crate::tiff::tests::{short, tiff_holding};
use crate::tiff::{DESCRIPTION_TAG, FileKind, ORIENTATION_TAG};
use crate::tiff_rewrite::open_for_rewriting;
use crate::tiff_rewrite::tests::FailingStorage;
use crate::xmp::{PhotoMetadata, packet_for, packet_padded_to, parse_xmp, read_metadata};
use crate::{MetadataChange, read_photo_metadata as read_through_the_public_api};

const ICC_PROFILE_RESOURCE: u16 = 1039;
const GUIDES_RESOURCE: u16 = 1032;
const ASCII: u16 = 2;
const SHORT: u16 = 3;

const COLOR_MODE_DATA: &[u8] = b"a palette";
const LAYERS: &[u8] = b"the layers and their masks, which nothing may touch";
const IMAGE_DATA: &[u8] = b"\0\0the merged picture";
const OLD_CAPTION: &str = "Old caption";

pub(crate) fn resources(held: &[(u16, &[u8])]) -> Vec<u8> {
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

pub(crate) fn psd(version: u16, resources: &[u8]) -> Vec<u8> {
    let mut file = b"8BPS".to_vec();
    file.extend(version.to_be_bytes());
    file.extend([0; 20]);
    file.extend((COLOR_MODE_DATA.len() as u32).to_be_bytes());
    file.extend(COLOR_MODE_DATA);
    file.extend((resources.len() as u32).to_be_bytes());
    file.extend(resources);
    match version {
        2 => file.extend((LAYERS.len() as u64).to_be_bytes()),
        _ => file.extend((LAYERS.len() as u32).to_be_bytes()),
    }
    file.extend(LAYERS);
    file.extend(IMAGE_DATA);
    file
}

fn old_fields() -> MetadataFields {
    MetadataFields {
        description: Some(OLD_CAPTION.to_owned()),
        city: Some("Lund".to_owned()),
        ..MetadataFields::default()
    }
}

fn old_packet() -> Vec<u8> {
    packet_for(&PhotoMetadata {
        fields: old_fields(),
        ..PhotoMetadata::default()
    })
    .into_bytes()
}

fn exif_saying_the_caption() -> Vec<u8> {
    tiff_holding(
        Endian::Big,
        &[
            (
                DESCRIPTION_TAG,
                ASCII,
                format!("{OLD_CAPTION}\0").into_bytes(),
            ),
            (ORIENTATION_TAG, SHORT, short(Endian::Big, 1)),
        ],
    )
}

// Everything Photoshop saves a caption in, among resources that are none of ours.
fn captioned_resources() -> Vec<u8> {
    resources(&[
        (IPTC_DIGEST_RESOURCE, &[7; 16]),
        (IIM_RESOURCE, &encode_iim(&old_fields())),
        (GUIDES_RESOURCE, b"guides"),
        (XMP_RESOURCE, &old_packet()),
        (EXIF_RESOURCE, &exif_saying_the_caption()),
        (ICC_PROFILE_RESOURCE, b"a profile"),
    ])
}

fn saved_as(name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    fs::write(&path, bytes).unwrap();
    (folder, path)
}

fn sidecar_beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".xmp");
    name.into()
}

fn change_saved_to(path: &Path, edit: impl FnOnce(&mut PhotoMetadata)) -> Result<()> {
    let before = read_photo_metadata(path).unwrap();
    let mut after = before.clone();
    edit(&mut after);
    write_metadata_change(path, &MetadataChange::between(&before, &after))
}

// The bytes before the resources section, its resources and the bytes after it.
fn parts_of(file: &[u8]) -> (&[u8], &[u8], &[u8]) {
    let start = 26 + 4 + COLOR_MODE_DATA.len() + 4;
    let length = u32::from_be_bytes(file[start - 4..start].try_into().unwrap()) as usize;
    (
        &file[..start - 4],
        &file[start..start + length],
        &file[start + length..],
    )
}

fn resource(block: &[u8], id: u16) -> Option<Vec<u8>> {
    let (spans, _) = resource_spans(block).unwrap();
    data_of(block, &spans, id).map(<[u8]>::to_vec)
}

fn typed_in(metadata: &mut PhotoMetadata) {
    metadata.fields.description = Some("Opening night".to_owned());
    metadata.fields.keywords = vec!["premiere".to_owned()];
    metadata.set_rating(Rating::new(4).unwrap());
}

#[test]
fn a_psd_or_psb_takes_a_caption_inside_and_every_other_byte_stays() {
    for (name, version) in [("a.psd", 1), ("a.psb", 2)] {
        for held in [captioned_resources(), resources(&[(GUIDES_RESOURCE, b"g")])] {
            let original = psd(version, &held);
            let (_folder, path) = saved_as(name, &original);

            change_saved_to(&path, typed_in).unwrap();

            let written = fs::read(&path).unwrap();
            let (head, new_resources, tail) = parts_of(&written);
            assert_eq!(head, parts_of(&original).0, "{name}");
            assert_eq!(tail, parts_of(&original).2, "{name}");
            for id in [GUIDES_RESOURCE, ICC_PROFILE_RESOURCE] {
                assert_eq!(resource(new_resources, id), resource(&held, id), "{name}");
            }
            let shown = read_through_the_public_api(&path).unwrap();
            assert_eq!(shown.fields.description.as_deref(), Some("Opening night"));
            assert_eq!(shown.rating, Rating::new(4).unwrap());
            let iim = decode_iim(&resource(new_resources, IIM_RESOURCE).unwrap()).unwrap();
            assert_eq!(iim.keywords, ["premiere"], "{name}");
            assert_eq!(resource(new_resources, IPTC_DIGEST_RESOURCE), None);
            let packet = resource(new_resources, XMP_RESOURCE).unwrap();
            let packet = String::from_utf8(packet).unwrap();
            assert!(packet.ends_with("<?xpacket end=\"w\"?>\n"), "{packet}");
            let padded_from = packet.find("</x:xmpmeta>").unwrap();
            assert!(packet.len() - padded_from >= 2048, "{name}");
            assert!(!sidecar_beside(&path).exists(), "{name}");
        }
    }
}

#[test]
fn the_exif_block_of_a_psd_follows_the_caption_and_the_turn_but_is_never_added() {
    let with_exif = captioned_resources();
    for (held, expected_orientation) in [(with_exif, Some(6)), (resources(&[]), None)] {
        let (_folder, path) = saved_as("a.psd", &psd(1, &held));

        change_saved_to(&path, |metadata| {
            metadata.orientation = Some(Orientation::Rotate90);
            metadata.fields.description = Some("Opening night".to_owned());
        })
        .unwrap();

        let written = fs::read(&path).unwrap();
        let (_, new_resources, _) = parts_of(&written);
        let exif = resource(new_resources, EXIF_RESOURCE);
        assert_eq!(exif.is_some(), expected_orientation.is_some());
        let inside = read_held_blocks(&path).unwrap();
        assert_eq!(inside.orientation, expected_orientation);
        let description = inside.repeats.get(&DESCRIPTION_TAG).cloned().flatten();
        let expected = expected_orientation.map(|_| b"Opening night\0".to_vec());
        assert_eq!(description, expected);
        let shown = read_photo_metadata(&path).unwrap();
        assert_eq!(shown.orientation, Some(Orientation::Rotate90));
    }
}

#[test]
fn a_psd_that_cannot_be_rewritten_keeps_the_change_in_its_sidecar() {
    let whole = psd(1, &captioned_resources());
    let cut_off = whole[..whole.len() - IMAGE_DATA.len() - 8].to_vec();
    let packet_twice = resources(&[(XMP_RESOURCE, &old_packet()), (XMP_RESOURCE, b"")]);
    let garbled_packet = resources(&[(XMP_RESOURCE, b"<x:xmpmeta")]);
    let cases: &[(&str, Vec<u8>, bool)] = &[
        ("read-only", whole, true),
        ("ends inside its layers", cut_off, false),
        ("holds its packet twice", psd(1, &packet_twice), false),
        (
            "holds a packet nothing can read",
            psd(1, &garbled_packet),
            false,
        ),
        ("is no Photoshop file", b"not a picture".to_vec(), false),
        ("is empty", Vec::new(), false),
    ];
    for (what, original, is_read_only) in cases {
        let (_folder, path) = saved_as("a.psd", original);
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(*is_read_only);
        fs::set_permissions(&path, permissions).unwrap();

        change_saved_to(&path, typed_in).unwrap();

        assert_eq!(&fs::read(&path).unwrap(), original, "{what}");
        let shown = read_photo_metadata(&path).unwrap();
        assert_eq!(shown.rating, Rating::new(4).unwrap(), "{what}");
        assert_eq!(shown.fields.keywords, ["premiere"], "{what}");
        assert!(sidecar_beside(&path).exists(), "{what}");
    }
}

#[test]
fn a_copy_is_not_put_over_a_psd_that_was_saved_while_it_was_being_made() {
    let (folder, path) = saved_as("a.psd", &psd(1, &captioned_resources()));
    let saved_meanwhile = psd(1, &resources(&[(GUIDES_RESOURCE, b"a new guide")]));

    let failure = rewrite_psd_file(
        &path,
        |_, _| {
            fs::write(&path, &saved_meanwhile).unwrap();
            Ok(NewBlocks {
                iim_block: Some(encode_iim(&old_fields())),
                xmp_packet: Some(old_packet()),
                ..NewBlocks::default()
            })
        },
        open_for_rewriting,
        |_| Ok(()),
    );

    assert!(
        matches!(failure, Err(MetaError::FileChanged)),
        "{failure:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), saved_meanwhile);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[test]
fn a_copy_is_not_started_on_a_disk_without_room_for_it() {
    for (free_bytes, is_started) in [(Some(99), false), (Some(100), true), (None, true)] {
        let checked = refuse_a_disk_too_full(free_bytes, 100);

        assert_eq!(checked.is_ok(), is_started, "{free_bytes:?}");
        let keeps_beside = checked.is_err_and(|refusal| refusal.leaves_the_file_unwritable());
        assert_eq!(keeps_beside, !is_started, "{free_bytes:?}");
    }
}

// As Photoshop saves it: a packet with room after it.
fn resources_with_room() -> Vec<u8> {
    let packet = old_packet();
    let packet = packet_padded_to(&packet, packet.len() + 4096).unwrap();
    resources(&[
        (IPTC_DIGEST_RESOURCE, &[7; 16]),
        (IIM_RESOURCE, &encode_iim(&old_fields())),
        (XMP_RESOURCE, &packet),
        (EXIF_RESOURCE, &exif_saying_the_caption()),
    ])
}

fn marked_and_turned(metadata: &mut PhotoMetadata) {
    metadata.set_rating(Rating::new(4).unwrap());
    metadata.set_label(Some(ColorLabel::Green));
    metadata.orientation = Some(Orientation::Rotate90);
}

fn assert_shows_the_marks_and_the_old_caption(path: &Path, when: &str) {
    let shown = read_photo_metadata(path).unwrap();
    assert_eq!(shown.rating, Rating::new(4).unwrap(), "{when}");
    assert_eq!(shown.label, Some(ColorLabel::Green), "{when}");
    assert_eq!(shown.orientation, Some(Orientation::Rotate90), "{when}");
    assert_eq!(
        shown.fields.description.as_deref(),
        Some(OLD_CAPTION),
        "{when}"
    );
    assert_eq!(shown.fields.city.as_deref(), Some("Lund"), "{when}");
}

fn ranges_of(file: &[u8], ids: &[u16]) -> Vec<Range<usize>> {
    let (head, held, _) = parts_of(file);
    let start = head.len() + 4;
    let (spans, _) = resource_spans(held).unwrap();
    spans
        .iter()
        .filter(|span| ids.contains(&span.id))
        .map(|span| start + span.data.start..start + span.data.end)
        .collect()
}

#[test]
fn marks_and_a_turn_that_fit_are_written_over_the_packet_and_the_orientation_alone() {
    let original = psd(1, &resources_with_room());
    let (folder, path) = saved_as("a.psd", &original);
    let same_file = folder.path().join("same file");
    fs::hard_link(&path, &same_file).unwrap();

    change_saved_to(&path, marked_and_turned).unwrap();

    let written = fs::read(&path).unwrap();
    assert_eq!(fs::read(&same_file).unwrap(), written);
    assert_eq!(written.len(), original.len());
    let may_change = ranges_of(&original, &[XMP_RESOURCE, EXIF_RESOURCE]);
    let changed_elsewhere = (0..written.len()).filter(|position| {
        written[*position] != original[*position]
            && !may_change.iter().any(|range| range.contains(position))
    });
    assert_eq!(changed_elsewhere.count(), 0);
    let exif = |file: &[u8]| resource(parts_of(file).1, EXIF_RESOURCE).unwrap();
    let exif_bytes_changed = exif(&written)
        .iter()
        .zip(exif(&original))
        .filter(|(new, old)| *new != old)
        .count();
    assert_eq!(exif_bytes_changed, 1);
    assert_shows_the_marks_and_the_old_caption(&path, "saved");
    assert!(!sidecar_beside(&path).exists());
}

#[test]
fn a_change_that_would_move_a_resource_is_saved_as_a_new_file() {
    let tight = resources(&[(XMP_RESOURCE, &old_packet())]);
    let locked = String::from_utf8(resources_with_room())
        .unwrap_or_else(|_| unreachable!("the resources of these tests are text"));
    let locked = locked.replace("end=\"w\"", "end=\"r\"").into_bytes();
    let upright_tag_missing = resources(&[
        (XMP_RESOURCE, &old_packet()),
        (
            EXIF_RESOURCE,
            &tiff_holding(Endian::Big, &[(DESCRIPTION_TAG, ASCII, b"a\0".to_vec())]),
        ),
    ]);
    type Edit = fn(&mut PhotoMetadata);
    let rate: Edit = |metadata| metadata.set_rating(Rating::new(4).unwrap());
    let turn: Edit = |metadata| metadata.orientation = Some(Orientation::Rotate90);
    let cases: &[(&str, Vec<u8>, Edit)] = &[
        ("a caption", resources_with_room(), typed_in),
        ("a packet with no room", tight, rate),
        ("a packet not to be written over", locked, rate),
        ("EXIF without an orientation", upright_tag_missing, turn),
    ];
    for (what, held, change) in cases {
        let original = psd(1, held);
        let (folder, path) = saved_as("a.psd", &original);
        let old_file = folder.path().join("old file");
        fs::hard_link(&path, &old_file).unwrap();

        change_saved_to(&path, change).unwrap();

        assert_eq!(fs::read(&old_file).unwrap(), original, "{what}");
        assert_ne!(fs::read(&path).unwrap(), original, "{what}");
    }
}

fn opened_for_writing(path: &Path, units_left: Option<usize>, stays_dead: bool) -> Failing {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    FailingStorage {
        file,
        units_left,
        units_spent: 0,
        stays_dead,
    }
}

type Failing = FailingStorage<File>;

fn mark_and_turn_through(path: &Path, storage: &mut Failing) -> Result<()> {
    let before = read_photo_metadata(path).unwrap();
    let mut after = before.clone();
    marked_and_turned(&mut after);
    let edit = EmbeddedEdit::of(MetadataChange::between(&before, &after));
    let sidecar = sidecar_beside(path);
    save_into_file_overwriting_through(path, &sidecar, FileKind::Photoshop, &edit, |_| Ok(storage))
}

#[test]
fn what_was_set_reads_back_wherever_writing_over_a_psd_stops() {
    let original = psd(1, &resources_with_room());
    let headline = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" xmlns:p=\"http://ns.adobe.com/photoshop/1.0/\"><p:Headline>Held beside</p:Headline></x:xmpmeta>";
    for held_beside in [None, Some(headline)] {
        let prepared = || {
            let (folder, path) = saved_as("a.psd", &original);
            if let Some(packet) = held_beside {
                fs::write(sidecar_beside(&path), packet).unwrap();
            }
            (folder, path)
        };
        let (_folder, path) = prepared();
        let mut whole = opened_for_writing(&path, None, true);
        mark_and_turn_through(&path, &mut whole).unwrap();
        assert_eq!(sidecar_beside(&path).exists(), held_beside.is_some());

        let early_and_late = [0, 1, 2, 3, whole.units_spent - 1, whole.units_spent];
        for units in (0..whole.units_spent).step_by(113).chain(early_and_late) {
            for stays_dead in [true, false] {
                let when = format!("cut after {units}, {stays_dead}, {held_beside:?}");
                let (_folder, path) = prepared();
                let mut storage = opened_for_writing(&path, Some(units), stays_dead);

                let _ = mark_and_turn_through(&path, &mut storage);

                assert_shows_the_marks_and_the_old_caption(&path, &when);
                let headline = read_photo_metadata(&path).unwrap().fields.headline;
                assert_eq!(headline.is_some(), held_beside.is_some(), "{when}");
                let written = fs::read(&path).unwrap();
                assert_eq!(parts_of(&written).0, parts_of(&original).0, "{when}");
                assert_eq!(parts_of(&written).2, parts_of(&original).2, "{when}");

                change_saved_to(&path, |metadata| {
                    metadata.fields.country = Some("Sweden".into());
                })
                .unwrap();
                assert_shows_the_marks_and_the_old_caption(&path, &when);
                let saved_next = fs::read(&path).unwrap();
                let packet = resource(parts_of(&saved_next).1, XMP_RESOURCE).unwrap();
                let inside = parse_xmp(&String::from_utf8_lossy(&packet))
                    .unwrap_or_else(|failure| panic!("{when}: still half written: {failure}"));
                let inside = read_metadata(&inside);
                assert_eq!(inside.fields.country.as_deref(), Some("Sweden"), "{when}");
                let beside = fs::read_to_string(sidecar_beside(&path)).unwrap_or_default();
                assert!(!beside.contains("WritingOver"), "{when}: {beside}");
            }
        }
    }
}

#[test]
fn a_psd_saved_by_another_program_before_it_is_written_over_is_left_to_it() {
    let (_folder, path) = saved_as("a.psd", &psd(1, &resources_with_room()));
    let saved_meanwhile = psd(1, &resources(&[(GUIDES_RESOURCE, b"a new guide")]));
    let before = read_photo_metadata(&path).unwrap();
    let mut after = before.clone();
    marked_and_turned(&mut after);
    let edit = EmbeddedEdit::of(MetadataChange::between(&before, &after));
    let sidecar = sidecar_beside(&path);

    let failure =
        save_into_file_overwriting_through(&path, &sidecar, FileKind::Photoshop, &edit, |path| {
            fs::write(path, &saved_meanwhile).unwrap();
            open_for_rewriting(path)
        });

    assert!(
        matches!(failure, Err(MetaError::FileChanged)),
        "{failure:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), saved_meanwhile);
    assert!(!sidecar.exists());
}

impl Storage for &mut Failing {
    fn sync(&mut self) -> std::io::Result<()> {
        (**self).sync()
    }

    fn truncate(&mut self, length: u64) -> std::io::Result<()> {
        (**self).truncate(length)
    }
}
