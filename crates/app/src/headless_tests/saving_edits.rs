use std::time::Duration;

use photorig_core::{Action, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::{Key, TextEdit};

use super::undo_marks::undo;
use super::*;
use crate::facts::tests::{exif_tiff, nef_rated_in_camera};
use crate::metadata::{EditedPhotos, SidecarStore};
use crate::work_gate::WorkGate;

const CAPTURED_AT: &str = "2026:12:01 10:00:00";

fn a_raw_and_jpeg_pair() -> TempDir {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", CAPTURED_AT)]);
    let raw = exif_tiff("NIKON Z 6", CAPTURED_AT, 1);
    std::fs::write(folder.path().join("a.NEF"), raw).unwrap();
    folder
}

fn rename_the_photo_at_the_cursor(app: &mut Harness, new_name: &'static str) {
    app.runtime.update(move |state, transaction| {
        state.apply(Action::RenameSelection, transaction);
        *state.rename_template_mut().unwrap() = TextEdit::new(new_name);
        state.apply_rename();
    });
    app.wait_for_the_file_operation();
}

fn rating_on_disk(app: &mut Harness, folder: &TempDir, name: &str) -> Rating {
    app.runtime.state.metadata.wait_for_saves();
    read_photo_metadata(&folder.path().join(name))
        .unwrap_or_default()
        .rating
}

fn files_in(folder: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_edit_after_a_rename_goes_to_the_new_names_of_both_files() {
    let folder = a_raw_and_jpeg_pair();
    let mut app = open(&folder);
    rename_the_photo_at_the_cursor(&mut app, "final");

    app.press(Key::Text("3".into()));

    assert_eq!(
        rating_on_disk(&mut app, &folder, "final.NEF"),
        Rating::new(3).unwrap()
    );
    assert_eq!(
        rating_on_disk(&mut app, &folder, "final.jpg"),
        Rating::new(3).unwrap()
    );
    assert_eq!(files_in(&folder), ["final.NEF", "final.jpg", "final.xmp"]);
}

#[test]
fn an_edit_after_an_undone_rename_goes_to_the_old_names_again() {
    let folder = a_raw_and_jpeg_pair();
    let mut app = open(&folder);
    app.press(Key::Text("1".into()));
    rename_the_photo_at_the_cursor(&mut app, "final");
    undo(&mut app);
    app.wait_for_the_file_operation();

    app.press(Key::Text("3".into()));

    assert_eq!(
        rating_on_disk(&mut app, &folder, "a.NEF"),
        Rating::new(3).unwrap()
    );
    assert_eq!(
        rating_on_disk(&mut app, &folder, "a.jpg"),
        Rating::new(3).unwrap()
    );
    assert_eq!(files_in(&folder), ["a.NEF", "a.jpg", "a.xmp"]);
}

#[test]
fn tagging_a_photo_keeps_a_rating_another_program_wrote_since_the_grid_showed_it() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ]);
    let jpeg = folder.path().join("b.jpg");
    let rated = |stars| PhotoMetadata {
        rating: Rating::new(stars).unwrap(),
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&jpeg, &rated(2)).unwrap();
    let mut app = open(&folder);
    app.wait_until("the marks to be read", |state| {
        state.photos.records()[1].rating == Rating::new(2).unwrap()
    });
    write_photo_metadata(&jpeg, &rated(5)).unwrap();
    app.press(Key::Right);

    app.press(Key::Text("t".into()));

    assert_eq!(
        rating_on_disk(&mut app, &folder, "b.jpg"),
        Rating::new(5).unwrap()
    );
    assert!(read_photo_metadata(&jpeg).unwrap().tagged);
    assert_eq!(
        app.state().photos.records()[1].rating,
        Rating::new(5).unwrap()
    );
}

#[test]
fn the_in_camera_rating_survives_a_time_shift_and_the_tag_given_after_it() {
    let folder = tempfile::tempdir().unwrap();
    let raw = folder.path().join("a.NEF");
    std::fs::write(&raw, nef_rated_in_camera("NIKON Z 6", CAPTURED_AT, 3)).unwrap();
    let mut app = open(&folder);
    shift_capture_time_by_an_hour(&mut app);
    assert_eq!(
        rating_on_disk(&mut app, &folder, "a.NEF"),
        Rating::new(3).unwrap()
    );

    app.press(Key::Text("t".into()));

    assert_eq!(
        rating_on_disk(&mut app, &folder, "a.NEF"),
        Rating::new(3).unwrap()
    );
    undo(&mut app);
    undo(&mut app);
    app.runtime.state.metadata.wait_for_saves();
    assert_eq!(files_in(&folder), ["a.NEF"]);
}

#[test]
fn undoing_a_rename_waits_for_the_edit_still_being_saved_under_the_new_name() {
    let folder = a_raw_and_jpeg_pair();
    let mut app = open(&folder);
    let slow_disk = WorkGate::default();
    app.runtime.state.metadata =
        EditedPhotos::new(SidecarStore::with_write_gate(slow_disk.clone()));
    rename_the_photo_at_the_cursor(&mut app, "final");
    slow_disk.hold();
    app.press(Key::Text("3".into()));
    let disk_catches_up = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        slow_disk.release();
    });

    app.runtime
        .update(|state, transaction| state.undo_from_toast(transaction));
    app.wait_for_the_file_operation();
    disk_catches_up.join().unwrap();

    assert_eq!(
        rating_on_disk(&mut app, &folder, "a.jpg"),
        Rating::new(3).unwrap()
    );
    assert_eq!(files_in(&folder), ["a.NEF", "a.jpg", "a.xmp"]);
}

fn shift_capture_time_by_an_hour(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.apply(Action::ShiftCaptureTime, transaction);
        state.shift_hours_mut().unwrap().insert("1");
        state.apply_shift_capture_time(transaction);
    });
    app.wait_until("the shift to end", |state| state.batch_jobs.is_idle());
}
