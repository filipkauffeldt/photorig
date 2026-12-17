use tempfile::TempDir;

use super::*;
use crate::facts::tests::nef_rated_in_camera;

const SHIFTED_TIME: &str = "2026-12-01 17:00:30";
const CAMERA_LINE: &str = "camera 17:00:00";

fn three_nefs_ten_seconds_apart() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, time) in [
        ("a.NEF", "2026:12:01 17:00:00"),
        ("b.NEF", "2026:12:01 17:00:10"),
        ("c.NEF", "2026:12:01 17:00:20"),
    ] {
        std::fs::write(
            folder.path().join(name),
            nef_rated_in_camera("NIKON Z 6", time, 0),
        )
        .unwrap();
    }
    folder
}

fn shift_the_first_photo_by_half_a_minute(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.click(state.browsing.order().get(0).unwrap(), Mods::default());
        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = "30".into();
        state.apply_shift_capture_time(transaction);
    });
    app.settle();
}

fn select_by_name(app: &mut Harness, name: &str) {
    app.runtime.update(|state, _| {
        let index = (0..state.photos.image_count())
            .find(|&index| state.photos.image_name(index) == name)
            .unwrap();
        state.click(index, Mods::default());
    });
    app.settle();
    app.wait_until("the shooting info", |state| {
        state
            .photos
            .shooting_info_of(state.photos.records()[state.browsing.cursor()].id)
            .is_some()
    });
}

#[test]
fn a_shifted_photo_keeps_its_corrected_time_after_it_is_selected() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);

    shift_the_first_photo_by_half_a_minute(&mut app);
    select_by_name(&mut app, "b.NEF");
    select_by_name(&mut app, "a.NEF");

    assert_eq!(app.visible_names(), ["b.NEF", "c.NEF", "a.NEF"]);
    assert_eq!(
        app.state().photos.records()[0]
            .capture_time
            .map(|time| time.to_string()),
        Some(SHIFTED_TIME.to_owned())
    );
    assert!(app.shows_text(SHIFTED_TIME));
}

#[test]
fn a_shifted_photo_shows_the_cameras_own_time_under_taken() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);

    shift_the_first_photo_by_half_a_minute(&mut app);
    select_by_name(&mut app, "a.NEF");

    assert!(app.shows_text(CAMERA_LINE));
    select_by_name(&mut app, "b.NEF");
    assert!(!app.shows_text(CAMERA_LINE));
}

#[test]
fn the_taken_row_follows_a_shift_made_while_the_photo_is_shown() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);
    select_by_name(&mut app, "a.NEF");
    assert!(app.shows_text("2026-12-01 17:00:00"));

    app.runtime.update(|state, transaction| {
        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = "30".into();
        state.apply_shift_capture_time(transaction);
    });
    app.settle();

    assert!(app.shows_text(SHIFTED_TIME));
    assert!(!app.shows_text("2026-12-01 17:00:00"));
}

#[test]
fn ctrl_z_puts_the_sort_order_and_the_taken_row_back() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);
    shift_the_first_photo_by_half_a_minute(&mut app);
    select_by_name(&mut app, "a.NEF");

    app.command_key('z');

    assert_eq!(app.visible_names(), ["a.NEF", "b.NEF", "c.NEF"]);
    assert!(app.shows_text("2026-12-01 17:00:00"));
    assert!(!app.shows_text(CAMERA_LINE));

    app.key_with(Key::Command('z'), shift_command());

    assert_eq!(app.visible_names(), ["b.NEF", "c.NEF", "a.NEF"]);
    assert!(app.shows_text(SHIFTED_TIME));
}

#[test]
fn a_reopened_shift_dialog_starts_from_zero_again() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);

    app.runtime.update(|state, _| {
        state.click(state.browsing.order().get(0).unwrap(), Mods::default());
        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = "30".into();
    });
    app.settle();
    app.press(Key::Escape);

    let seconds_text = |app: &mut Harness| {
        let mut seconds = None;
        app.runtime.update(|state, _| {
            seconds = state.shift_seconds_mut().map(|edit| edit.text.clone());
        });
        seconds
    };
    assert_eq!(seconds_text(&mut app), None);

    app.runtime.update(|state, _| {
        state.click(state.browsing.order().get(0).unwrap(), Mods::default());
        state.open_shift_time();
    });
    app.settle();

    assert_eq!(seconds_text(&mut app), Some("0".to_owned()));
    app.click("shift-seconds");
    app.type_text("30");
    app.click_view("−");
    assert!(app.shows_text("2026-12-01 16:59:30"));
}
