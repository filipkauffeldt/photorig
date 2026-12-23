use std::path::Path;

use photorig_core::{Action, Rating};
use photorig_meta::read_photo_metadata;
use rune::{CloseResponse, Key, TextEdit};

use super::*;
use crate::facts::tests::exif_tiff;
use crate::state::Overlay;

pub(super) const NOT_SAVED: &str = "Metadata not saved: a.jpg";
const WELL_PAST_ANY_TOAST: f64 = 30.0;

pub(super) fn one_jpeg() -> TempDir {
    photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01")])
}

pub(super) fn make_unreadable(path: &Path) -> Vec<u8> {
    let original = std::fs::read(path).unwrap();
    std::fs::write(path, b"no jpeg any more").unwrap();
    original
}

pub(super) fn repair(path: &Path, original: &[u8]) {
    std::fs::write(path, original).unwrap();
}

pub(super) fn rate_three(app: &mut Harness) {
    app.press(Key::Text("3".into()));
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
}

pub(super) fn open_with_an_unsaved_rating(folder: &TempDir) -> (Harness, Vec<u8>) {
    let mut app = open(folder);
    app.wait_for_the_current_fields();
    let original = make_unreadable(&folder.path().join("a.jpg"));
    rate_three(&mut app);
    (app, original)
}

pub(super) fn view(app: &mut Harness, folder: &Path) {
    let folder = folder.to_owned();
    app.runtime
        .update(move |state, transaction| state.view_only(&folder, transaction));
    app.wait_until_the_folder_is_shown();
    app.wait_for_the_current_fields();
}

pub(super) fn rating_on_disk(path: &Path) -> Rating {
    read_photo_metadata(path).unwrap().rating
}

pub(super) fn press_button(app: &mut Harness, label: &str) {
    app.click_at(app.labelled("button", label));
}

pub(super) fn press_retry_and_wait_for_the_save(app: &mut Harness) {
    press_button(app, "Retry");
    app.wait_until("the retry", |state| state.metadata.unsaved().is_empty());
}

fn delete_the_photo(app: &mut Harness, folder: &TempDir) {
    app.runtime.update(|state, transaction| {
        state.open_delete_confirmation();
        state.confirm_delete(transaction);
    });
    app.settle();
    let request = app.runtime.take_trash_requests().remove(0);
    std::fs::remove_file(folder.path().join("a.jpg")).unwrap();
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
}

pub(super) fn close_response(app: &mut Harness) -> CloseResponse {
    let mut answer = CloseResponse::Close;
    app.runtime
        .update(|state, _| answer = state.ask_before_closing());
    app.settle();
    answer
}

#[test]
fn a_failed_save_stays_visible_for_as_long_as_it_is_unsaved() {
    let folder = one_jpeg();
    let (mut app, _) = open_with_an_unsaved_rating(&folder);

    app.runtime.frame(WELL_PAST_ANY_TOAST);
    app.runtime.frame(WELL_PAST_ANY_TOAST);
    app.settle();

    assert!(app.shows_text(NOT_SAVED));
}

#[test]
fn the_next_edit_of_a_file_saves_what_failed_before_it() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair(&jpeg, &original);

    app.runtime.update(|state, transaction| {
        state.apply(Action::ToggleTag, transaction);
    });
    app.runtime.state.metadata.wait_for_saves();
    app.settle();

    let saved = read_photo_metadata(&jpeg).unwrap();
    assert_eq!(
        (saved.rating, saved.tagged),
        (Rating::new(3).unwrap(), true)
    );
    assert!(!app.shows_text(NOT_SAVED));
}

#[test]
fn coming_back_to_a_folder_shows_the_edit_that_is_not_saved_yet() {
    let folder = one_jpeg();
    let elsewhere = photo_folder(&[("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02")]);
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair(&folder.path().join("a.jpg"), &original);

    view(&mut app, elsewhere.path());
    assert!(app.shows_text(NOT_SAVED));
    view(&mut app, folder.path());

    assert_eq!(
        app.state().photos.records()[0].rating,
        Rating::new(3).unwrap()
    );
}

#[test]
fn quitting_with_an_unsaved_edit_asks_first() {
    let folder = one_jpeg();
    let (mut app, _) = open_with_an_unsaved_rating(&folder);

    assert_eq!(close_response(&mut app), CloseResponse::Defer);
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));
    assert!(app.shows_text("1 photo not saved"));
}

#[test]
fn an_edit_that_cannot_reach_an_unreadable_companion_is_reported_as_unsaved() {
    let folder = one_jpeg();
    let raw = exif_tiff("NIKON Z 6", "2026:12:01 10:00:01", 1);
    std::fs::write(folder.path().join("a.NEF"), raw).unwrap();
    make_unreadable(&folder.path().join("a.jpg"));
    let mut app = open(&folder);
    app.wait_for_the_current_fields();

    rate_three(&mut app);

    assert!(app.shows_text(NOT_SAVED));
}

#[test]
fn retry_saves_the_edit_and_takes_the_notice_away() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair(&jpeg, &original);

    press_retry_and_wait_for_the_save(&mut app);

    assert_eq!(rating_on_disk(&jpeg), Rating::new(3).unwrap());
    assert!(!app.shows_text(NOT_SAVED));
}

#[test]
fn many_unsaved_photos_share_one_notice_with_their_count() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ]);
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    app.key_with(Key::Command('a'), command());
    for name in ["a.jpg", "b.jpg"] {
        make_unreadable(&folder.path().join(name));
    }

    rate_three(&mut app);

    assert!(app.shows_text("2 photos not saved"));
    assert!(!app.shows_text(NOT_SAVED));
}

#[test]
fn undoing_an_unsaved_edit_leaves_the_file_as_it_was() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    app.runtime.update(|state, transaction| {
        state.apply(Action::Undo, transaction);
    });
    repair(&jpeg, &original);

    press_retry_and_wait_for_the_save(&mut app);

    assert_eq!(rating_on_disk(&jpeg), Rating::default());
    assert_eq!(app.state().photos.records()[0].rating, Rating::default());
}

#[test]
fn retry_on_quitting_keeps_asking_until_the_edit_is_saved() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    close_response(&mut app);

    press_button(&mut app, "Retry");
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));
    repair(&jpeg, &original);
    press_button(&mut app, "Retry");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(rating_on_disk(&jpeg), Rating::new(3).unwrap());
    assert_eq!(close_response(&mut app), CloseResponse::Close);
}

#[test]
fn closing_with_everything_saved_asks_nothing() {
    let folder = one_jpeg();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    app.press(Key::Text("3".into()));

    assert_eq!(close_response(&mut app), CloseResponse::Close);
}

#[test]
fn an_unsaved_edit_follows_its_photo_when_it_is_renamed() {
    let folder = one_jpeg();
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    app.runtime.update(|state, transaction| {
        state.apply(Action::RenameSelection, transaction);
        *state.rename_template_mut().unwrap() = TextEdit::new("final");
        state.apply_rename();
    });
    app.wait_for_the_file_operation();
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
    let renamed = folder.path().join("final.jpg");
    repair(&renamed, &original);
    assert!(app.shows_text("Metadata not saved: final.jpg"));

    press_retry_and_wait_for_the_save(&mut app);

    assert_eq!(rating_on_disk(&renamed), Rating::new(3).unwrap());
}

#[test]
fn deleting_a_photo_drops_its_unsaved_edit() {
    let folder = one_jpeg();
    let (mut app, _) = open_with_an_unsaved_rating(&folder);
    delete_the_photo(&mut app, &folder);

    assert!(app.state().metadata.unsaved().is_empty());
    assert!(!app.shows_text(NOT_SAVED));
}

#[test]
fn shifting_the_capture_time_first_saves_what_failed() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair(&jpeg, &original);

    app.runtime.update(|state, transaction| {
        state.apply(Action::ShiftCaptureTime, transaction);
        *state.shift_hours_mut().unwrap() = TextEdit::new("1");
        state.apply_shift_capture_time(transaction);
    });
    app.wait_until("the shift", |state| state.batch_jobs.is_idle());

    assert!(app.state().metadata.unsaved().is_empty());
    assert_eq!(rating_on_disk(&jpeg), Rating::new(3).unwrap());
}

#[test]
fn undoing_an_edit_of_a_deleted_photo_writes_nothing() {
    let folder = one_jpeg();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    rate_three(&mut app);

    delete_the_photo(&mut app, &folder);
    app.runtime.update(|state, transaction| {
        state.apply(Action::Undo, transaction);
    });
    app.runtime.state.metadata.wait_for_saves();
    app.settle();

    assert!(app.state().metadata.unsaved().is_empty());
}

fn rect_of(app: &Harness, key: &str) -> [f32; 4] {
    let elements = app.runtime.elements();
    let element = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(key));
    element.unwrap_or_else(|| panic!("no element {key:?}")).rect
}

#[test]
fn apply_can_be_pressed_while_the_notice_is_showing() {
    let folder = one_jpeg();
    let (mut app, _) = open_with_an_unsaved_rating(&folder);
    assert!(app.shows_text(NOT_SAVED));

    let [notice_x, _, notice_width, _] = rect_of(&app, "unsaved-notice");
    let [action_rows_x, ..] = rect_of(&app, "metadata-actions");
    assert!(notice_x + notice_width <= action_rows_x);
    press_button(&mut app, "Apply");

    assert!(matches!(app.state().overlay.top, Overlay::TemplatePicker));
}

#[test]
fn an_export_fails_a_photo_whose_companion_jpeg_is_not_saved() {
    let folder = one_jpeg();
    let raw = exif_tiff("NIKON Z 6", "2026:12:01 10:00:01", 1);
    std::fs::write(folder.path().join("a.NEF"), raw).unwrap();
    make_unreadable(&folder.path().join("a.jpg"));
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    rate_three(&mut app);
    let target = tempfile::tempdir().unwrap();
    let chosen = target.path().to_owned();

    app.runtime.update(|state, _| {
        state.open_export_dialog();
        state.set_export_folder(chosen);
        state.run_export();
    });
    app.wait_until("the export", |state| state.batch_jobs.is_idle());
    app.settle();

    let toast = app.state().notices.toast().unwrap();
    assert_eq!(toast.message, "Export failed");
    assert!(toast.detail.as_deref().unwrap().contains("is not saved"));
    assert!(!target.path().join("a.NEF").exists());
}

pub(super) fn copy_to_a_new_folder(app: &mut Harness) -> TempDir {
    let destination = tempfile::tempdir().unwrap();
    let chosen = destination.path().to_owned();
    app.runtime
        .update(move |state, _| state.copy_selection_to(&chosen));
    app.wait_until("the copy", |state| state.batch_jobs.is_idle());
    destination
}

#[test]
fn a_copy_first_saves_what_failed() {
    let folder = one_jpeg();
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair(&folder.path().join("a.jpg"), &original);

    let destination = copy_to_a_new_folder(&mut app);

    assert_eq!(
        rating_on_disk(&destination.path().join("a.jpg")),
        Rating::new(3).unwrap()
    );
}

#[test]
fn a_copy_fails_a_photo_whose_metadata_is_not_saved() {
    let folder = one_jpeg();
    let (mut app, _) = open_with_an_unsaved_rating(&folder);

    let destination = copy_to_a_new_folder(&mut app);

    let toast = app.state().notices.toast().unwrap();
    assert_eq!(toast.message, "Cannot copy");
    assert!(toast.detail.as_deref().unwrap().contains("is not saved"));
    assert!(!destination.path().join("a.jpg").exists());
}
