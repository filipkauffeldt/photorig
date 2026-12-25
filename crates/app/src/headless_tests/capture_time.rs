use tempfile::TempDir;

use super::held_photos::switch_to;
use super::*;
use crate::facts::tests::nef_rated_in_camera;
use crate::state::Overlay;

const SHIFTED_TIME: &str = "2026-12-01 17:00:30";
const CAMERA_LINE: &str = "camera 17:00:00";
const SHIFT_LABEL: &str = "Shifting capture time";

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

fn start_shifting_the_first_photo_by_half_a_minute(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.click(state.browsing.order().get(0).unwrap(), Mods::default());
        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = "30".into();
        state.apply_shift_capture_time(transaction);
    });
    app.settle();
}

fn wait_for_the_shift(app: &mut Harness) {
    app.wait_until("the shift to end", |state| state.batch_jobs.is_idle());
}

fn shift_the_first_photo_by_half_a_minute(app: &mut Harness) {
    start_shifting_the_first_photo_by_half_a_minute(app);
    wait_for_the_shift(app);
}

fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

fn hold_the_shift_worker(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.capture_time_shifts.hold_the_worker());
}

fn release_the_shift_worker(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.capture_time_shifts.release_the_worker());
}

fn select_every_photo(app: &mut Harness) {
    app.command_key('a');
    app.settle();
}

fn open_the_shift_dialog_for_half_a_minute(app: &mut Harness) {
    app.runtime.update(|state, _| {
        state.open_shift_time();
        state.shift_seconds_mut().unwrap().text = "30".into();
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
            .has_read_shooting_info_of(state.photos.records()[state.browsing.cursor()].id)
    });
}

#[test]
fn a_shift_made_while_capture_times_are_still_being_read_keeps_the_shifted_time() {
    let elsewhere = three_nefs_ten_seconds_apart();
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&elsewhere);
    let scanned_before = app.state().facts_gate.arrivals();
    app.runtime.update(|state, transaction| {
        state.facts_gate.hold_after(1);
        state.open_folder(folder.path(), transaction);
    });
    app.wait_until("one file read and the next one held", |state| {
        state.facts_gate.arrivals() == scanned_before + 2
    });
    select_by_name(&mut app, "a.NEF");

    open_the_shift_dialog_for_half_a_minute(&mut app);
    app.click("confirm-shift");
    wait_for_the_shift(&mut app);
    app.runtime.update(|state, _| state.facts_gate.release());
    app.wait_until("every capture fact", |state| {
        state.photos.has_read_every_capture_fact()
    });

    let records = app.state().photos.records();
    let shifted = records[0].capture_time.map(|time| time.to_string());
    assert_eq!(shifted.as_deref(), Some(SHIFTED_TIME));
    assert_eq!(records[0].camera.model.as_deref(), Some("NIKON Z 6"));
    let size = std::fs::metadata(folder.path().join("a.NEF"))
        .unwrap()
        .len();
    assert_eq!(records[0].file_size, size);
    assert!(records[1].capture_time.is_some());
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
    wait_for_the_shift(&mut app);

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
    assert!(app.is_disabled("confirm-shift"));
    app.click("shift-seconds");
    app.type_text("30");
    app.click_view("−");
    assert!(app.shows_text("2026-12-01 16:59:30"));
}

#[test]
fn a_running_shift_shows_its_progress_in_the_footer_and_clears_it_when_done() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);
    hold_the_shift_worker(&mut app);
    select_every_photo(&mut app);

    open_the_shift_dialog_for_half_a_minute(&mut app);
    app.click("confirm-shift");

    assert!(app.shows("batch-progress"));
    assert!(app.shows_text(SHIFT_LABEL));
    assert!(app.shows_text("0 of 3"));
    assert!(app.shows("batch-progress-cancel"));
    assert!(matches!(app.state().overlay.top, Overlay::None));
    release_the_shift_worker(&mut app);
    app.wait_until("the shift's toast", |state| {
        state
            .notices
            .toast()
            .is_some_and(|toast| toast.message == "Shifted 3 photos")
    });
    wait_for_the_shift(&mut app);
    assert!(!app.shows("batch-progress"));
    assert!(app.state().notices.toast().unwrap().undo.is_some());
}

#[test]
fn cancelling_before_the_worker_starts_shifts_nothing() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);
    hold_the_shift_worker(&mut app);
    select_every_photo(&mut app);
    open_the_shift_dialog_for_half_a_minute(&mut app);
    app.click("confirm-shift");

    app.click("batch-progress-cancel");
    release_the_shift_worker(&mut app);
    wait_for_the_shift(&mut app);

    assert_eq!(toast_message(&app).as_deref(), Some("Time shift cancelled"));
    assert!(!folder.path().join("a.xmp").exists());
    assert_eq!(app.visible_names(), ["a.NEF", "b.NEF", "c.NEF"]);
    assert!(!app.shows("batch-progress"));
    app.command_key('z');
    assert!(!folder.path().join("a.xmp").exists());
}

#[test]
fn a_finished_shift_sorts_by_the_new_times_once_the_worker_is_done() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);

    start_shifting_the_first_photo_by_half_a_minute(&mut app);
    wait_for_the_shift(&mut app);

    assert_eq!(app.visible_names(), ["b.NEF", "c.NEF", "a.NEF"]);
    assert_eq!(toast_message(&app).as_deref(), Some("Shifted 1 photo"));
    assert!(folder.path().join("a.xmp").exists());
}

#[test]
fn closing_while_a_shift_runs_asks_first() {
    let folder = three_nefs_ten_seconds_apart();
    let mut app = open(&folder);
    hold_the_shift_worker(&mut app);
    start_shifting_the_first_photo_by_half_a_minute(&mut app);

    let mut answer = rune::CloseResponse::Close;
    app.runtime
        .update(|state, _| answer = state.ask_before_closing());

    assert_eq!(answer, rune::CloseResponse::Defer);
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));
    release_the_shift_worker(&mut app);
    wait_for_the_shift(&mut app);
    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn opening_another_folder_mid_shift_leaves_that_folder_alone() {
    let shoot = three_nefs_ten_seconds_apart();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(
        elsewhere.path().join("z.NEF"),
        nef_rated_in_camera("NIKON Z 6", "2026:12:01 17:00:00", 0),
    )
    .unwrap();
    let mut app = open(&shoot);
    hold_the_shift_worker(&mut app);
    select_every_photo(&mut app);
    open_the_shift_dialog_for_half_a_minute(&mut app);
    app.click("confirm-shift");
    app.runtime.update(|state, transaction| {
        state.open_folder(elsewhere.path(), transaction);
    });
    app.wait_until("the other folder is listed", |state| {
        state.photos.image_count() == 1
    });
    app.wait_for_the_capture_facts();

    release_the_shift_worker(&mut app);
    app.wait_until("the shift's notice", |state| {
        state
            .notices
            .toast()
            .is_some_and(|toast| toast.message == "Shifted 3 photos")
    });
    wait_for_the_shift(&mut app);

    assert_eq!(app.visible_names(), ["z.NEF"]);
    assert_eq!(
        app.state().photos.records()[0]
            .capture_time
            .map(|time| time.to_string()),
        Some("2026-12-01 17:00:00".to_owned())
    );
    assert!(shoot.path().join("a.xmp").exists());
    assert!(!elsewhere.path().join("z.xmp").exists());
    assert!(app.state().notices.toast().unwrap().undo.is_none());
    app.command_key('z');
    assert!(shoot.path().join("a.xmp").exists());
}

#[test]
fn undoing_after_another_folder_was_opened_leaves_its_photos_alone() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 17:00:00")]);
    let other = photo_folder(&[("c.jpg", "NIKON Z 6", "2026:11:05 08:00:00")]);
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    shift_the_first_photo_by_half_a_minute(&mut app);
    switch_to(&mut app, &other);
    let before = std::fs::read(other.path().join("c.jpg")).unwrap();

    app.command_key('z');
    wait_for_the_shift(&mut app);
    app.runtime.state.metadata.wait_for_saves();

    assert!(toast_message(&app).is_none());
    assert_eq!(std::fs::read(other.path().join("c.jpg")).unwrap(), before);
}
