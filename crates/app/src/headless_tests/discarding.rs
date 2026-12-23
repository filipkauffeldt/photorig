use std::fs::File;
use std::path::Path;
use std::time::{Duration, SystemTime};

use photorig_core::{Action, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::{CloseResponse, Key, TextEdit};

use super::background_file_operations::{
    hold_the_file_operation, release_the_file_operation, start_copy,
};
use super::failed_saves::{
    NOT_SAVED, close_response, copy_to_a_new_folder, make_unreadable, one_jpeg,
    open_with_an_unsaved_rating, press_button, press_retry_and_wait_for_the_save, rate_three,
    rating_on_disk, repair, view,
};
use super::videos::{label_of, movie_of};
use super::*;
use crate::facts::tests::exif_tiff;
use crate::metadata::{EditedPhotos, SidecarStore};
use crate::state::{Overlay, RestartWait};
use crate::work_gate::WorkGate;

const CAPTION_ON_DISK: &str = "Fans arrive";

fn two_jpegs() -> TempDir {
    photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ])
}

fn write_on_disk(photo: &Path, rating: u8, caption: &str) {
    let mut metadata = PhotoMetadata {
        rating: Rating::new(rating).unwrap(),
        ..PhotoMetadata::default()
    };
    metadata.fields.description = Some(caption.to_owned());
    write_photo_metadata(photo, &metadata).unwrap();
}

// Far enough back that nothing takes the file for changed since it was read.
fn repair_as_it_was_long_ago(photo: &Path, original: &[u8]) {
    repair(photo, original);
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    let file = File::options().write(true).open(photo).unwrap();
    file.set_modified(an_hour_ago).unwrap();
}

fn open_saving_through(folder: &TempDir, disk: &WorkGate) -> Harness {
    let mut app = open(folder);
    app.runtime.state.metadata = EditedPhotos::new(SidecarStore::with_write_gate(disk.clone()));
    app.runtime
        .update(|state, _| state.show_current_photo_in_inspector());
    app.wait_for_the_current_fields();
    app
}

fn ask_to_discard(app: &mut Harness) {
    press_button(app, "Discard");
    assert!(matches!(
        app.state().overlay.top,
        Overlay::ConfirmDiscard(_)
    ));
}

fn confirm_and_wait_for_the_photos(app: &mut Harness) {
    app.click("confirm-discard");
    app.wait_until("the discard", |state| state.batch_jobs.is_idle());
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
}

fn discard(app: &mut Harness) {
    ask_to_discard(app);
    confirm_and_wait_for_the_photos(app);
}

fn unsaved_names(app: &Harness) -> Vec<String> {
    (app.state().metadata.unsaved().one_file_per_photo().iter())
        .map(|file| crate::library::file_name(file))
        .collect()
}

fn shown_rating(app: &Harness, name: &str) -> Rating {
    app.state().photos.records()[index_of_named_photo(app, name)].rating
}

fn undo(app: &mut Harness) {
    app.command_key('z');
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
}

#[test]
fn discarding_shows_what_is_on_disk_in_the_grid_the_inspector_filters_and_search() {
    let folder = two_jpegs();
    let jpeg = folder.path().join("a.jpg");
    write_on_disk(&jpeg, 0, CAPTION_ON_DISK);
    write_on_disk(&folder.path().join("b.jpg"), 3, "");
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    let original = make_unreadable(&jpeg);
    rate_three(&mut app);
    app.command_key('i');
    app.type_text(" late");
    app.press(Key::Escape);
    app.runtime.state.metadata.wait_for_saves();
    app.click("filter-star-0");
    app.command_key('f');
    app.type_text("late");
    assert_eq!(app.visible_names(), ["a.jpg"]);
    repair(&jpeg, &original);

    discard(&mut app);

    assert!(!app.shows_text(NOT_SAVED));
    assert!(app.visible_names().is_empty());
    assert_eq!(shown_rating(&app, "a.jpg"), Rating::default());
    app.press(Key::Escape);
    assert_eq!(app.visible_names(), ["b.jpg"]);
    app.click("filter-clear");
    app.click_at(app.position("c0"));
    app.wait_for_the_current_fields();
    let caption = app.state().current_fields().unwrap().description.clone();
    assert_eq!(caption.as_deref(), Some(CAPTION_ON_DISK));
    assert!(app.shows_text(CAPTION_ON_DISK));
}

#[test]
fn a_file_that_cannot_be_read_either_shows_as_unreadable_metadata_does() {
    let folder = tempfile::tempdir().unwrap();
    let raw = exif_tiff("NIKON Z 6", "2026:12:01 10:00:01", 1);
    std::fs::write(folder.path().join("a.NEF"), raw).unwrap();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    std::fs::write(folder.path().join("a.xmp"), b"no xml").unwrap();
    rate_three(&mut app);

    discard(&mut app);
    app.wait_until("the unreadable photo to be reported", |state| {
        state.notices.toast().is_some()
    });

    assert!(app.state().metadata.unsaved().is_empty());
    assert_eq!(shown_rating(&app, "a.NEF"), Rating::default());
    assert!(app.state().current_fields().is_none());
    let toast = app.state().notices.toast().unwrap();
    assert!(toast.message.contains("a.NEF"), "{}", toast.message);
}

#[test]
fn after_discarding_the_photo_can_be_sent_and_the_restart_waits_no_more() {
    let folder = one_jpeg();
    let raw = exif_tiff("NIKON Z 6", "2026:12:01 10:00:01", 1);
    std::fs::write(folder.path().join("a.NEF"), raw).unwrap();
    make_unreadable(&folder.path().join("a.jpg"));
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    rate_three(&mut app);
    assert_eq!(app.state().restart_wait(), RestartWait::UnsavedMetadata);

    discard(&mut app);

    assert_eq!(app.state().restart_wait(), RestartWait::Nothing);
    let destination = copy_to_a_new_folder(&mut app);
    assert!(destination.path().join("a.NEF").exists());
    assert_eq!(close_response(&mut app), CloseResponse::Close);
}

#[test]
fn the_question_names_one_photo_counts_several_and_keeps_them_unless_answered_discard() {
    let folder = two_jpegs();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    make_unreadable(&folder.path().join("a.jpg"));
    rate_three(&mut app);
    ask_to_discard(&mut app);
    assert!(app.shows_text("a.jpg"));
    app.press(Key::Enter);
    assert!(matches!(app.state().overlay.top, Overlay::None));

    app.key_with(Key::Command('a'), command());
    make_unreadable(&folder.path().join("b.jpg"));
    app.type_text("4");
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
    ask_to_discard(&mut app);
    assert!(app.shows_text("2 photos"));
    app.press(Key::Escape);
    ask_to_discard(&mut app);
    app.click("cancel-discard");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(unsaved_names(&app), ["a.jpg", "b.jpg"]);
    assert_eq!(shown_rating(&app, "a.jpg"), Rating::new(4).unwrap());
}

#[test]
fn a_change_still_being_written_when_the_question_is_asked_is_not_discarded() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let disk = WorkGate::default();
    let mut app = open_saving_through(&folder, &disk);
    let original = make_unreadable(&jpeg);
    rate_three(&mut app);
    disk.hold();
    app.type_text("t");

    ask_to_discard(&mut app);
    app.click("confirm-discard");
    disk.release();
    app.wait_until("the discard", |state| state.batch_jobs.is_idle());

    assert!(app.shows_text(NOT_SAVED));
    repair(&jpeg, &original);
    press_retry_and_wait_for_the_save(&mut app);
    let saved = read_photo_metadata(&jpeg).unwrap();
    assert_eq!((saved.rating, saved.tagged), (Rating::default(), true));
}

#[test]
fn a_save_that_succeeds_while_the_question_is_open_is_not_undone() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    ask_to_discard(&mut app);
    repair(&jpeg, &original);
    app.runtime
        .update(|state, _| state.retry_unsaved_metadata());
    app.wait_until("the retry", |state| state.metadata.unsaved().is_empty());

    confirm_and_wait_for_the_photos(&mut app);

    assert_eq!(rating_on_disk(&jpeg), Rating::new(3).unwrap());
    assert_eq!(shown_rating(&app, "a.jpg"), Rating::new(3).unwrap());
    undo(&mut app);
    assert_eq!(rating_on_disk(&jpeg), Rating::default());
}

#[test]
fn a_photo_that_fails_while_the_question_is_open_is_not_discarded() {
    let folder = two_jpegs();
    let disk = WorkGate::default();
    let mut app = open_saving_through(&folder, &disk);
    make_unreadable(&folder.path().join("a.jpg"));
    rate_three(&mut app);
    app.press(Key::Right);
    app.wait_for_the_current_fields();
    make_unreadable(&folder.path().join("b.jpg"));
    disk.hold();
    app.type_text("3");
    ask_to_discard(&mut app);
    disk.release();
    app.wait_until("the second failure", |state| {
        state.metadata.unsaved().one_file_per_photo().len() == 2
    });

    confirm_and_wait_for_the_photos(&mut app);

    assert_eq!(unsaved_names(&app), ["b.jpg"]);
    assert_eq!(shown_rating(&app, "b.jpg"), Rating::new(3).unwrap());
}

#[test]
fn what_was_typed_before_the_question_is_discarded_and_not_saved_again() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    write_on_disk(&jpeg, 0, CAPTION_ON_DISK);
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    app.command_key('i');
    app.type_text(" late");
    let (x, y) = app.labelled("button", "Discard");

    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.settle();
    app.runtime.state.metadata.wait_for_saves();
    app.runtime.pointer_up(x, y);
    app.settle();
    repair(&jpeg, &original);
    confirm_and_wait_for_the_photos(&mut app);
    app.wait_for_the_current_fields();

    assert_eq!(app.state().focused_field(), None);
    assert!(app.shows_text(CAPTION_ON_DISK));
    assert!(app.state().metadata.unsaved().is_empty());
    let saved = read_photo_metadata(&jpeg).unwrap();
    assert_eq!(saved.fields.description.as_deref(), Some(CAPTION_ON_DISK));
}

#[test]
fn undo_does_not_bring_back_what_was_discarded() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    app.type_text("0");
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
    repair(&jpeg, &original);
    discard(&mut app);

    undo(&mut app);

    assert_eq!(rating_on_disk(&jpeg), Rating::default());
    assert_eq!(shown_rating(&app, "a.jpg"), Rating::default());
}

#[test]
fn the_other_photos_of_a_step_can_still_be_undone() {
    let folder = two_jpegs();
    let jpeg = folder.path().join("a.jpg");
    let saved = folder.path().join("b.jpg");
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    let original = make_unreadable(&jpeg);
    app.key_with(Key::Command('a'), command());
    rate_three(&mut app);
    repair(&jpeg, &original);
    discard(&mut app);

    undo(&mut app);

    assert_eq!(rating_on_disk(&saved), Rating::default());
    assert_eq!(rating_on_disk(&jpeg), Rating::default());
}

#[test]
fn a_video_is_discarded_and_counted_beside_the_photo_of_its_name() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let video = folder.path().join("a.MOV");
    std::fs::write(&video, movie_of(75)).unwrap();
    write_on_disk(&video, 1, "");
    let video_sidecar = folder.path().join("a.MOV.xmp");
    let mut app = open_listed_folder(&folder, 2);
    app.key_with(Key::Command('a'), command());
    app.wait_for_the_current_fields();
    let original = make_unreadable(&jpeg);
    let sidecar = make_unreadable(&video_sidecar);
    rate_three(&mut app);
    assert!(app.shows_text("2 files not saved"));
    repair(&jpeg, &original);
    repair(&video_sidecar, &sidecar);

    ask_to_discard(&mut app);
    let Overlay::ConfirmDiscard(question) = &app.state().overlay.top else {
        unreachable!();
    };
    assert_eq!(question.subject(), "2 files");
    confirm_and_wait_for_the_photos(&mut app);

    assert!(app.state().metadata.unsaved().is_empty());
    assert_eq!(shown_rating(&app, "a.MOV"), Rating::new(1).unwrap());
    let video = index_of_named_photo(&app, "a.MOV");
    app.wait_until("the length of the video", |state| {
        state.loader.video_length(video).is_some()
    });
    app.settle();
    let tile = format!("unreadable{video}");
    assert_eq!(label_of(&app, &tile).as_deref(), Some("MOV · 1:15"));
}

#[test]
fn a_file_operation_can_still_be_undone() {
    let folder = two_jpegs();
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    app.press(Key::Right);
    app.runtime.update(|state, transaction| {
        state.apply(Action::RenameSelection, transaction);
        *state.rename_template_mut().unwrap() = TextEdit::new("final");
        state.apply_rename();
    });
    app.wait_for_the_file_operation();
    repair(&folder.path().join("a.jpg"), &original);

    discard(&mut app);

    assert!(app.state().notices.toast().unwrap().undo.is_some());
}

#[test]
fn a_folder_come_back_to_shows_what_was_discarded_from_elsewhere_as_on_disk() {
    let folder = one_jpeg();
    let elsewhere = photo_folder(&[("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02")]);
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair_as_it_was_long_ago(&folder.path().join("a.jpg"), &original);
    view(&mut app, elsewhere.path());

    discard(&mut app);
    view(&mut app, folder.path());

    assert_eq!(shown_rating(&app, "a.jpg"), Rating::default());
}

#[test]
fn leaving_the_folder_while_the_discarded_photos_are_read_keeps_nothing_of_them() {
    let folder = one_jpeg();
    let elsewhere = photo_folder(&[("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02")]);
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair_as_it_was_long_ago(&folder.path().join("a.jpg"), &original);
    ask_to_discard(&mut app);
    app.runtime
        .update(|state, _| state.away_check.hold_the_worker());
    app.click("confirm-discard");
    view(&mut app, elsewhere.path());

    app.runtime
        .update(|state, _| state.away_check.release_the_worker());
    app.wait_until("the discard", |state| state.batch_jobs.is_idle());
    view(&mut app, folder.path());

    assert_eq!(shown_rating(&app, "a.jpg"), Rating::default());
}

#[test]
fn nothing_is_discarded_while_a_file_operation_holds_the_photos() {
    let folder = one_jpeg();
    let (mut app, _) = open_with_an_unsaved_rating(&folder);
    let destination = tempfile::tempdir().unwrap();
    hold_the_file_operation(&mut app);
    start_copy(&mut app, &destination);

    press_button(&mut app, "Discard");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(app.shows_text("Wait for the copy, move or rename in progress to finish"));
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
}

#[test]
fn file_operations_and_edits_wait_until_the_discarded_photos_are_read() {
    let folder = one_jpeg();
    let jpeg = folder.path().join("a.jpg");
    let (mut app, original) = open_with_an_unsaved_rating(&folder);
    repair(&jpeg, &original);
    ask_to_discard(&mut app);
    app.runtime
        .update(|state, _| state.away_check.hold_the_worker());
    app.click("confirm-discard");

    app.type_text("4");
    let destination = tempfile::tempdir().unwrap();
    start_copy(&mut app, &destination);
    assert!(app.shows_text("Wait for the discard in progress to finish"));
    assert_eq!(rating_on_disk(&jpeg), Rating::default());
    app.runtime
        .update(|state, _| state.away_check.release_the_worker());
    app.wait_until("the discard", |state| state.batch_jobs.is_idle());
    app.runtime.state.metadata.wait_for_saves();

    assert_eq!(rating_on_disk(&jpeg), Rating::new(4).unwrap());
    assert_eq!(shown_rating(&app, "a.jpg"), Rating::new(4).unwrap());
}

#[test]
fn the_photos_are_released_when_reading_them_again_panics() {
    let folder = one_jpeg();
    let (mut app, _) = open_with_an_unsaved_rating(&folder);
    ask_to_discard(&mut app);
    app.runtime
        .update(|state, _| state.away_check.hold_the_worker());
    app.click("confirm-discard");

    app.runtime
        .update(|state, _| state.away_check.release_the_worker_into_a_panic());
    app.wait_until("the discard", |state| state.batch_jobs.is_idle());

    app.type_text("5");
    app.runtime.state.metadata.wait_for_saves();
    app.settle();

    assert!(!app.state().metadata.unsaved().holds_changes());
    assert!(app.shows_text(NOT_SAVED));
}

#[test]
fn a_selection_of_several_shows_what_is_on_disk() {
    let folder = two_jpegs();
    let jpeg = folder.path().join("b.jpg");
    write_on_disk(&folder.path().join("a.jpg"), 0, CAPTION_ON_DISK);
    write_on_disk(&jpeg, 0, CAPTION_ON_DISK);
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    app.key_with(Key::Command('a'), command());
    let original = make_unreadable(&jpeg);
    rate_three(&mut app);
    repair(&jpeg, &original);

    discard(&mut app);

    assert!(app.shows_text(CAPTION_ON_DISK));
}
