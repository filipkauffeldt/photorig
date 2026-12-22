use std::path::Path;

use photorig_core::Rating;
use photorig_preview::{RgbaImage, encode_jpeg};

use super::*;
use crate::facts::tests::exif_tiff;
use crate::state::canonical;

fn write_raw(folder: &Path, name: &str, model: &str, capture_time: &str) {
    std::fs::write(folder.join(name), exif_tiff(model, capture_time, 1)).unwrap();
}

fn sony_pair_folder() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    write_raw(
        folder.path(),
        "DSC00001.ARW",
        "ILCE-7M4",
        "2026:12:01 10:00:00",
    );
    let jpeg = jpeg_taken_with("ILCE-7M4", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.path().join("DSC00001.JPG"), jpeg).unwrap();
    folder
}

const CANON_METADATA_UUID: [u8; 16] = [
    0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48,
];

fn iso_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let box_length = u32::try_from(body.len() + 8).unwrap();
    [&box_length.to_be_bytes()[..], kind, body].concat()
}

fn canon_cr3(model: &str, capture_time: &str) -> Vec<u8> {
    let grey = RgbaImage {
        width: 160,
        height: 120,
        pixels: [90, 90, 90, 255].repeat(160 * 120),
    };
    let thumbnail = encode_jpeg(&grey, 80).unwrap();
    let thumbnail_header = [0, 0, 0, 0, 0, 160, 0, 120];
    let thumbnail_length = u32::try_from(thumbnail.len()).unwrap().to_be_bytes();
    let thumbnail_body = [
        &thumbnail_header[..],
        &thumbnail_length,
        &[0, 1, 0, 0],
        &thumbnail,
    ]
    .concat();
    let canon_metadata = [
        &CANON_METADATA_UUID[..],
        &iso_box(b"CMT1", &exif_tiff(model, capture_time, 1)),
        &iso_box(b"THMB", &thumbnail_body),
    ]
    .concat();
    let movie = iso_box(b"moov", &iso_box(b"uuid", &canon_metadata));
    [iso_box(b"ftyp", b"crx \0\0\0\x01crx isom"), movie].concat()
}

fn canon_pair_folder() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let raw = canon_cr3("Canon EOS R6", "2026:12:01 10:00:00");
    std::fs::write(folder.path().join("IMG_0001.CR3"), raw).unwrap();
    let jpeg = jpeg_taken_with("Canon EOS R6", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.path().join("IMG_0001.JPG"), jpeg).unwrap();
    folder
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn rate_and_save(app: &mut Harness, stars: &str) {
    app.type_text(stars);
    app.runtime.update(|state, _| state.save_before_closing());
}

#[test]
fn a_folder_lists_sony_and_canon_raws_with_their_cameras() {
    let folder = tempfile::tempdir().unwrap();
    write_raw(
        folder.path(),
        "DSC00001.ARW",
        "ILCE-7M4",
        "2026:12:01 10:00:00",
    );
    write_raw(
        folder.path(),
        "IMG_0002.CR2",
        "Canon EOS 5D Mark III",
        "2026:12:01 10:00:05",
    );
    std::fs::write(folder.path().join("notes.txt"), "not a photo").unwrap();

    let app = open(&folder);

    assert_eq!(app.visible_names(), ["DSC00001.ARW", "IMG_0002.CR2"]);
    let cameras: Vec<Option<&str>> = (app.state().photos.records().iter())
        .map(|record| record.camera.model.as_deref())
        .collect();
    assert_eq!(cameras, [Some("ILCE-7M4"), Some("Canon EOS 5D Mark III")]);
}

#[test]
fn an_arw_and_its_jpeg_open_as_one_photo() {
    let folder = sony_pair_folder();

    let app = open(&folder);

    assert_eq!(app.visible_names(), ["DSC00001.ARW"]);
    assert_eq!(
        app.state().photos.records()[0].companion,
        Some(canonical(folder.path()).join("DSC00001.JPG"))
    );
}

#[test]
fn rating_an_arw_writes_a_sidecar_and_leaves_the_raw_untouched() {
    let folder = sony_pair_folder();
    let raw_before = std::fs::read(folder.path().join("DSC00001.ARW")).unwrap();
    let mut app = open(&folder);

    rate_and_save(&mut app, "4");

    let sidecar = std::fs::read_to_string(folder.path().join("DSC00001.xmp")).unwrap();
    assert!(sidecar.contains("<xmp:Rating>4</xmp:Rating>"), "{sidecar}");
    let raw_after = std::fs::read(folder.path().join("DSC00001.ARW")).unwrap();
    assert_eq!(raw_after, raw_before);
    let reopened = restart(app);
    assert_eq!(
        reopened.state().photos.records()[0].rating,
        Rating::new(4).unwrap()
    );
}

#[test]
fn moving_an_arw_pair_moves_the_jpeg_and_the_sidecar_with_it() {
    let folder = sony_pair_folder();
    let destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    rate_and_save(&mut app, "2");

    app.runtime.update(|state, _| {
        state.select(0);
        state.move_selection_to(&canonical(destination.path()));
    });
    app.wait_for_the_file_operation();

    assert_eq!(names_in(folder.path()), Vec::<String>::new());
    assert_eq!(
        names_in(destination.path()),
        ["DSC00001.ARW", "DSC00001.JPG", "DSC00001.xmp"]
    );
}

#[test]
fn a_cr3_and_its_jpeg_open_as_one_photo_of_its_camera() {
    let folder = canon_pair_folder();

    let app = open(&folder);

    assert_eq!(app.visible_names(), ["IMG_0001.CR3"]);
    let record = &app.state().photos.records()[0];
    assert_eq!(
        record.companion,
        Some(canonical(folder.path()).join("IMG_0001.JPG"))
    );
    assert_eq!(record.camera.model.as_deref(), Some("Canon EOS R6"));
}

#[test]
fn rating_a_cr3_writes_a_sidecar_and_leaves_the_raw_untouched() {
    let folder = canon_pair_folder();
    let raw_before = std::fs::read(folder.path().join("IMG_0001.CR3")).unwrap();
    let mut app = open(&folder);

    rate_and_save(&mut app, "5");

    let sidecar = std::fs::read_to_string(folder.path().join("IMG_0001.xmp")).unwrap();
    assert!(sidecar.contains("<xmp:Rating>5</xmp:Rating>"), "{sidecar}");
    let raw_after = std::fs::read(folder.path().join("IMG_0001.CR3")).unwrap();
    assert_eq!(raw_after, raw_before);
    let reopened = restart(app);
    assert_eq!(
        reopened.state().photos.records()[0].rating,
        Rating::new(5).unwrap()
    );
}

#[test]
fn moving_a_cr3_pair_moves_the_jpeg_and_the_sidecar_with_it() {
    let folder = canon_pair_folder();
    let destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    rate_and_save(&mut app, "3");

    app.runtime.update(|state, _| {
        state.select(0);
        state.move_selection_to(&canonical(destination.path()));
    });
    app.wait_for_the_file_operation();

    assert_eq!(names_in(folder.path()), Vec::<String>::new());
    assert_eq!(
        names_in(destination.path()),
        ["IMG_0001.CR3", "IMG_0001.JPG", "IMG_0001.xmp"]
    );
}
