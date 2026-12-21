use photorig_core::{Action, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::Key;

use super::undo_marks::undo;
use super::*;
use crate::facts::tests::nef_rated_in_camera;

const CAPTURED_AT: &str = "2026:12:01 10:00:00";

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
fn tagging_a_photo_keeps_a_rating_another_program_wrote_since_the_grid_showed_it() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ]);
    let jpeg = folder.path().join("b.jpg");
    let rated = |stars| PhotoMetadata {
        rating: Rating(stars),
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&jpeg, &rated(2)).unwrap();
    let mut app = open(&folder);
    app.wait_until("the marks to be read", |state| {
        state.photos.records()[1].rating == Rating(2)
    });
    write_photo_metadata(&jpeg, &rated(5)).unwrap();
    app.press(Key::Right);

    app.press(Key::Text("t".into()));

    assert_eq!(rating_on_disk(&mut app, &folder, "b.jpg"), Rating(5));
    assert!(read_photo_metadata(&jpeg).unwrap().tagged);
    assert_eq!(app.state().photos.records()[1].rating, Rating(5));
}

#[test]
fn the_in_camera_rating_survives_a_time_shift_and_the_tag_given_after_it() {
    let folder = tempfile::tempdir().unwrap();
    let raw = folder.path().join("a.NEF");
    std::fs::write(&raw, nef_rated_in_camera("NIKON Z 6", CAPTURED_AT, 3)).unwrap();
    let mut app = open(&folder);
    shift_capture_time_by_an_hour(&mut app);
    assert_eq!(rating_on_disk(&mut app, &folder, "a.NEF"), Rating(3));

    app.press(Key::Text("t".into()));

    assert_eq!(rating_on_disk(&mut app, &folder, "a.NEF"), Rating(3));
    undo(&mut app);
    undo(&mut app);
    app.runtime.state.metadata.wait_for_saves();
    assert_eq!(files_in(&folder), ["a.NEF"]);
}

fn shift_capture_time_by_an_hour(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.apply(Action::ShiftCaptureTime, transaction);
        state.shift_hours_mut().unwrap().insert("1");
        state.apply_shift_capture_time(transaction);
    });
    app.wait_until("the shift to end", |state| state.batch_jobs.is_idle());
}
