use photorig_core::Action;
use rune::Tx;

use super::videos::label_of;
use super::*;

// The UUID of the box holding Canon's metadata, https://exiftool.org/TagNames/Canon.html#uuid.
const CANON_METADATA_UUID: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len() + 8).unwrap();
    [&length.to_be_bytes()[..], kind, body].concat()
}

// ISO/IEC 23008-12: a HEIF of which only the tables are there, its one item the JPEG stamp.
fn heif_with_stamp(stamp: Option<&[u8]>) -> Vec<u8> {
    let file_type = boxed(b"ftyp", b"heic\0\0\0\0mif1heic");
    let meta = |stamp_position: usize| {
        let item_count = u16::from(stamp.is_some()).to_be_bytes();
        let mut entries = [&[0; 4][..], &item_count].concat();
        let mut locations = [&[0, 0, 0, 0, 0x44, 0][..], &item_count].concat();
        if let Some(stamp) = stamp {
            entries.extend(boxed(b"infe", b"\x02\0\0\0\0\x01\0\0jpeg\0"));
            locations.extend([0, 1, 0, 0, 0, 1]);
            locations.extend((stamp_position as u32).to_be_bytes());
            locations.extend((stamp.len() as u32).to_be_bytes());
        }
        let tables = [boxed(b"iinf", &entries), boxed(b"iloc", &locations)].concat();
        boxed(b"meta", &[&[0; 4][..], &tables].concat())
    };
    let stamp_position = file_type.len() + meta(0).len() + 8;
    let data = boxed(b"mdat", stamp.unwrap_or_default());
    [file_type, meta(stamp_position), data].concat()
}

// A CR3 as shot in HDR PQ: a `CISZ` box stands where the thumbnail's JPEG would.
fn hdr_pq_cr3() -> Vec<u8> {
    let empty_tiff = b"II*\0\x08\0\0\0\0\0\0\0\0\0";
    let thumbnail = [&[0; 16][..], &boxed(b"CISZ", &[0; 12])].concat();
    let metadata = [boxed(b"CMT1", empty_tiff), boxed(b"THMB", &thumbnail)].concat();
    let metadata_box = boxed(b"uuid", &[&CANON_METADATA_UUID[..], &metadata].concat());
    [
        boxed(b"ftyp", b"crx \0\0\0\x01crx isom"),
        boxed(b"moov", &metadata_box),
    ]
    .concat()
}

#[test]
fn a_heif_and_an_hdr_pq_raw_stand_as_tiles_wherever_their_picture_would_be_hevc() {
    let folder = tempfile::tempdir().unwrap();
    let stamp = jpeg_taken_with("NIKON Z 8", "2026:12:01 10:00:00", 1);
    let files = [
        ("bare.HIF", heif_with_stamp(None)),
        ("broken.HIF", boxed(b"ftyp", b"heic\0\0\0\0")),
        ("pq.CR3", hdr_pq_cr3()),
        ("stamped.HIF", heif_with_stamp(Some(&stamp))),
    ];
    for (name, bytes) in &files {
        std::fs::write(folder.path().join(name), bytes).unwrap();
    }
    let mut app = open_listed_folder(&folder, files.len());
    let [bare, broken, pq, stamped] = files.map(|(name, _)| index_of_named_photo(&app, name));
    app.wait_until("the pictures were asked for", |state| {
        let stamp_texture = state.thumbnails.any_texture(stamped, &state.loader);
        stamp_texture.size() != (0, 0)
            && [bare, broken, pq]
                .iter()
                .all(|&index| state.loader.is_unreadable(index))
    });
    app.settle();

    let grid = |index: usize| format!("unreadable{index}");
    assert_eq!(label_of(&app, &grid(bare)).as_deref(), Some("HIF"));
    assert_eq!(label_of(&app, &grid(pq)).as_deref(), Some("CR3 · HDR PQ"));
    assert_eq!(label_of(&app, &grid(broken)).as_deref(), Some("Unreadable"));
    assert!(!app.shows(&grid(stamped)));

    for (index, label) in [(stamped, "HIF"), (pq, "CR3 · HDR PQ")] {
        app.type_text("g");
        app.click(&format!("c{index}"));
        app.type_text("e");
        app.runtime.update(|state, _| {
            state.apply(Action::ZoomIn, &mut Tx::default());
        });
        app.settle();
        assert_eq!(label_of(&app, "stage-unreadable").as_deref(), Some(label));
    }
}
