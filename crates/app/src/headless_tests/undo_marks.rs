use photorig_core::{ColorLabel, Orientation, Rating};
use photorig_meta::read_photo_metadata;
use rune::Key;

use super::*;
use crate::facts::tests::exif_tiff;

const NAMES: [&str; 5] = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"];

type MarksOnDisk = (Rating, Option<ColorLabel>, bool, Option<Orientation>);

type MarkingKeys = fn(&mut Harness);

pub(super) fn five_photos() -> TempDir {
    photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:03"),
        ("d.jpg", "NIKON Z 6", "2026:12:01 10:00:04"),
        ("e.jpg", "NIKON Z 6", "2026:12:01 10:00:05"),
    ])
}

fn a_raw_beside_four_jpegs() -> TempDir {
    let folder = five_photos();
    std::fs::remove_file(folder.path().join("a.jpg")).unwrap();
    let raw = exif_tiff("NIKON Z 6", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.path().join("a.NEF"), raw).unwrap();
    folder
}

fn marks_on_disk(app: &mut Harness, folder: &TempDir, name: &str) -> MarksOnDisk {
    app.runtime.state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&folder.path().join(name)).unwrap_or_default();
    (saved.rating, saved.label, saved.tagged, saved.orientation)
}

pub(super) fn marks_shown(
    app: &Harness,
    index: usize,
) -> (Rating, Option<ColorLabel>, bool, Orientation) {
    let state = app.state();
    let record = &state.photos.records()[index];
    (
        record.rating,
        record.label,
        record.tagged,
        state.photos.orientation_of(index),
    )
}

pub(super) fn undo(app: &mut Harness) {
    app.command_key('z');
}

pub(super) fn redo(app: &mut Harness) {
    app.key_with(Key::Command('z'), shift_command());
}

pub(super) fn caption_of(app: &Harness, index: usize) -> String {
    let photo = app.state().photos.records()[index].id;
    app.state()
        .metadata
        .fields(photo)
        .and_then(|fields| fields.description.clone())
        .unwrap_or_default()
}

fn assert_each_mark_undoes_and_redoes(folder: &TempDir, name: &str) {
    let marks: [(&str, MarkingKeys); 4] = [
        ("rating", |app| app.type_text("3")),
        ("label", |app| app.command_key('2')),
        ("tag", |app| app.type_text("t")),
        ("rotation", |app| app.key_with(Key::Right, command())),
    ];
    let mut app = open(folder);
    for (mark, apply) in marks {
        let shown_before = marks_shown(&app, 0);
        let saved_before = marks_on_disk(&mut app, folder, name);
        apply(&mut app);
        let shown_after = marks_shown(&app, 0);
        let saved_after = marks_on_disk(&mut app, folder, name);
        assert_ne!(shown_before, shown_after, "{mark} changed nothing");

        undo(&mut app);
        assert_eq!(marks_shown(&app, 0), shown_before, "undo of {mark}");
        assert_eq!(marks_on_disk(&mut app, folder, name), saved_before);
        redo(&mut app);
        assert_eq!(marks_shown(&app, 0), shown_after, "redo of {mark}");
        assert_eq!(marks_on_disk(&mut app, folder, name), saved_after);
    }
}

#[test]
fn each_mark_on_a_jpeg_is_undone_and_redone_in_the_photo_and_on_disk() {
    let folder = five_photos();

    assert_each_mark_undoes_and_redoes(&folder, "a.jpg");
}

#[test]
fn each_mark_on_a_raw_is_undone_and_redone_in_its_sidecar() {
    let folder = a_raw_beside_four_jpegs();

    assert_each_mark_undoes_and_redoes(&folder, "a.NEF");
}

#[test]
fn a_rating_given_to_five_selected_photos_is_undone_in_one_step() {
    let folder = five_photos();
    let mut app = open(&folder);
    app.click("c1");
    app.type_text("2");

    app.command_key('a');
    app.type_text("5");
    undo(&mut app);

    let ratings: Vec<Rating> = (0..5).map(|index| marks_shown(&app, index).0).collect();
    assert_eq!(
        ratings,
        [
            Rating::default(),
            Rating::new(2).unwrap(),
            Rating::default(),
            Rating::default(),
            Rating::default()
        ]
    );
    for (name, rating) in NAMES.iter().zip(ratings) {
        assert_eq!(marks_on_disk(&mut app, &folder, name).0, rating);
    }
    undo(&mut app);
    assert_eq!(marks_shown(&app, 1).0, Rating::default());
}

#[test]
fn undo_takes_back_a_rating_before_the_caption_typed_earlier() {
    let folder = five_photos();
    let mut app = open(&folder);
    app.command_key('i');
    app.type_text("Fans arrive");
    app.press(Key::Escape);

    app.type_text("4");
    undo(&mut app);

    assert_eq!(marks_shown(&app, 0).0, Rating::default());
    assert_eq!(caption_of(&app, 0), "Fans arrive");
    undo(&mut app);
    assert_eq!(caption_of(&app, 0), "");
}

#[test]
fn marks_read_from_disk_are_not_undone() {
    let folder = five_photos();
    let rated_elsewhere = photorig_meta::PhotoMetadata {
        rating: Rating::new(4).unwrap(),
        ..photorig_meta::PhotoMetadata::default()
    };
    photorig_meta::write_photo_metadata(&folder.path().join("b.jpg"), &rated_elsewhere).unwrap();
    let mut app = open(&folder);
    app.click("c1");

    undo(&mut app);

    assert_eq!(marks_shown(&app, 1).0, Rating::new(4).unwrap());
}
