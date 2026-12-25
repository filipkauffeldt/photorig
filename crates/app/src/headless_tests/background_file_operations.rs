use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use photorig_core::Action;
use rune::TextEdit;

use super::*;
use crate::file_ops::{self, RenamePlan};
use crate::library;
use crate::state::{FileOperationReport, Overlay, canonical};

const THREE_PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
];

pub(super) fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn folder_name(folder: &TempDir) -> String {
    library::file_name(&canonical(folder.path()))
}

pub(super) fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

fn toast_offers_undo(app: &Harness) -> bool {
    (app.state().notices.toast()).is_some_and(|toast| toast.undo.is_some())
}

pub(super) fn hold_the_file_operation(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.file_operations.hold_workers());
}

pub(super) fn release_the_file_operation(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.file_operations.release_workers());
}

pub(super) fn start_copy(app: &mut Harness, destination: &TempDir) {
    let destination = canonical(destination.path());
    app.runtime
        .update(move |state, _| state.copy_selection_to(&destination));
    app.settle();
}

pub(super) fn start_move(app: &mut Harness, destination: &TempDir) {
    let destination = canonical(destination.path());
    app.runtime
        .update(move |state, _| state.move_selection_to(&destination));
    app.settle();
}

fn start_rename(app: &mut Harness, template: &'static str) {
    app.runtime.update(move |state, transaction| {
        state.apply(Action::RenameSelection, transaction);
        *state.rename_template_mut().unwrap() = TextEdit::new(template);
        state.apply_rename();
    });
    app.settle();
}

fn open_with_every_photo_selected(folder: &TempDir) -> Harness {
    let mut app = open(folder);
    app.command_key('a');
    app
}

fn start_renaming_every_photo(app: &mut Harness) {
    app.command_key('a');
    start_rename(app, "new-{filename}");
}

fn ask_again_for_the_first_thumbnail(app: &mut Harness) {
    app.runtime.update(|state, _| state.thumbnails.forget(0));
    app.settle();
}

fn wait_for_the_first_thumbnail(app: &mut Harness) {
    app.wait_until("the thumbnail from the new name", |state| {
        state.loader.thumbnails_outstanding() == 0
            && !state.loader.is_unreadable(0)
            && (state.thumbnails.decoded(0)).is_some()
    });
}

#[test]
fn a_thumbnail_read_before_the_loader_heard_of_the_rename_is_read_again() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open(&folder);
    app.runtime
        .update(|state, _| state.file_operations.hold_workers_after(1));
    start_renaming_every_photo(&mut app);
    let first = folder.path().join("a.jpg");
    app.wait_until("the first photo renamed on disk", move |_| !first.exists());

    ask_again_for_the_first_thumbnail(&mut app);
    app.wait_until("the failed thumbnail", |state| {
        state.loader.is_unreadable(0)
    });
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    wait_for_the_first_thumbnail(&mut app);
}

#[test]
fn a_thumbnail_that_fails_after_the_loader_heard_of_the_rename_is_read_again() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open(&folder);
    app.wait_for_the_decoded_thumbnails();
    let asked_before = app.state().loader.thumbnail_decodes_arrived();
    app.runtime
        .update(|state, _| state.loader.hold_thumbnail_decodes());
    ask_again_for_the_first_thumbnail(&mut app);
    app.wait_until("the decode to know the old name", |state| {
        state.loader.thumbnail_decodes_arrived() > asked_before
    });

    start_renaming_every_photo(&mut app);
    app.wait_for_the_file_operation();
    app.runtime
        .update(|state, _| state.loader.release_thumbnail_decodes());

    wait_for_the_first_thumbnail(&mut app);
}

#[test]
fn a_copy_shows_its_progress_in_the_footer_and_leaves_the_originals_alone() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);

    start_copy(&mut app, &destination);

    assert!(app.shows_text(&format!("Copying to {}", folder_name(&destination))));
    assert!(app.shows_text("0 of 3"));
    assert!(app.shows("batch-progress-cancel"));
    assert!(names_in(destination.path()).is_empty());
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(toast_message(&app).as_deref(), Some("Copied 3 photos"));
    assert!(!toast_offers_undo(&app));
    assert!(!app.shows("batch-progress"));
}

#[test]
fn a_move_shows_its_progress_then_reloads_the_folder_without_the_moved_photos() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);

    start_move(&mut app, &destination);

    assert!(app.shows_text(&format!("Moving to {}", folder_name(&destination))));
    assert!(app.shows_text("0 of 3"));
    assert_eq!(app.state().photos.photo_count(), 3);
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(folder.path()).is_empty());
    assert_eq!(app.state().photos.photo_count(), 0);
    assert_eq!(toast_message(&app).as_deref(), Some("Moved 3 photos"));
    assert!(toast_offers_undo(&app));
}

#[test]
fn a_move_keeps_the_loader_and_the_pictures_of_the_photos_that_stay() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    app.wait_for_the_decoded_thumbnails();
    app.runtime.update(|state, _| state.select(0));
    let loader_before = Arc::clone(&app.state().loader);

    start_move(&mut app, &destination);
    app.wait_for_the_file_operation();

    assert!(Arc::ptr_eq(&loader_before, &app.state().loader));
    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg"]);
    assert!(app.state().thumbnails.decoded(1).is_some());
    assert!(app.state().thumbnails.decoded(2).is_some());
    let cursor = app.state().browsing.cursor();
    assert_eq!(app.state().photos.image_name(cursor), "b.jpg");
}

#[test]
fn a_rename_shows_its_progress_then_the_new_names_in_the_library() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);

    start_rename(&mut app, "trip");

    assert!(app.shows_text("Renaming 3 photos"));
    assert!(app.shows_text("0 of 3"));
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    assert_eq!(
        names_in(folder.path()),
        ["trip.jpg", "trip_1.jpg", "trip_2.jpg"]
    );
    assert_eq!(app.state().photos.image_name(0), "trip.jpg");
    assert_eq!(toast_message(&app).as_deref(), Some("Renamed 3 photos"));
    assert!(toast_offers_undo(&app));
}

#[test]
fn a_copy_cancelled_before_its_first_photo_copies_nothing_and_says_so() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_copy(&mut app, &destination);

    app.click("batch-progress-cancel");
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert!(names_in(destination.path()).is_empty());
    assert_eq!(toast_message(&app).as_deref(), Some("Copy cancelled"));
    assert!(!toast_offers_undo(&app));
}

#[test]
fn a_move_cancelled_before_its_first_photo_leaves_every_photo_where_it_was() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_move(&mut app, &destination);

    app.click("batch-progress-cancel");
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert!(names_in(destination.path()).is_empty());
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.image_count(), 3);
    assert_eq!(toast_message(&app).as_deref(), Some("Move cancelled"));
    assert!(!toast_offers_undo(&app));
}

#[test]
fn a_rename_cancelled_before_its_first_photo_changes_no_name() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_rename(&mut app, "trip");

    app.click("batch-progress-cancel");
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.image_name(0), "a.jpg");
    assert_eq!(toast_message(&app).as_deref(), Some("Rename cancelled"));
}

fn undo(app: &mut Harness) {
    app.command_key('z');
    app.wait_for_the_file_operation();
}

fn switch_to(app: &mut Harness, folder: &TempDir) {
    app.runtime.update(|state, transaction| {
        state.open_folder(folder.path(), transaction);
    });
    app.wait_for_the_capture_facts();
}

fn stop_after(photos: usize) -> impl FnMut(usize, &Path) -> ControlFlow<()> {
    move |position, _| match position < photos {
        true => ControlFlow::Continue(()),
        false => ControlFlow::Break(()),
    }
}

fn deliver_a_move_stopped_after(app: &mut Harness, photos: usize, destination: &TempDir) {
    let destination = canonical(destination.path());
    app.runtime.update(move |state, _| {
        let records = state.photos.records().to_vec();
        let outcome = file_ops::move_photos(&records, &destination, stop_after(photos));
        let folders_when_asked = state.folder.members.clone();
        state
            .file_operations
            .post()
            .send(FileOperationReport::Moved {
                destination,
                folders_when_asked,
                outcome,
            });
    });
    app.wait_for_the_file_operation();
}

#[test]
fn a_move_stopped_after_some_photos_keeps_them_moved_and_undo_brings_back_only_those() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);

    deliver_a_move_stopped_after(&mut app, 1, &destination);

    assert_eq!(
        toast_message(&app).as_deref(),
        Some("Move stopped after 1 photo")
    );
    assert!(toast_offers_undo(&app));
    assert_eq!(names_in(destination.path()), ["a.jpg"]);
    assert_eq!(names_in(folder.path()), ["b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.photo_count(), 2);
    undo(&mut app);
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(destination.path()).is_empty());
    assert_eq!(app.state().photos.image_count(), 3);
}

#[test]
fn a_copy_stopped_after_some_photos_says_how_many_and_offers_no_undo() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    app.runtime.update({
        let destination = canonical(destination.path());
        move |state, _| {
            let records = state.photos.records().to_vec();
            let outcome = file_ops::copy_photos(&records, &destination, |_| Ok(()), stop_after(2));
            state
                .file_operations
                .post()
                .send(FileOperationReport::Copied {
                    destination,
                    outcome,
                });
        }
    });
    app.wait_for_the_file_operation();

    assert_eq!(
        toast_message(&app).as_deref(),
        Some("Copy stopped after 2 photos")
    );
    assert!(!toast_offers_undo(&app));
    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg"]);
}

#[test]
fn a_rename_stopped_after_some_photos_keeps_those_names_and_undo_restores_them() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        let plans: Vec<RenamePlan> = (state.photos.records().iter())
            .map(|record| RenamePlan {
                record: record.clone(),
                new_base: format!(
                    "trip_{}",
                    record.path.file_stem().unwrap().to_string_lossy()
                ),
            })
            .collect();
        let outcome = file_ops::rename_photos(&plans, stop_after(1));
        let folders_when_asked = state.folder.members.clone();
        state
            .file_operations
            .post()
            .send(FileOperationReport::Renamed {
                folders_when_asked,
                outcome,
            });
    });
    app.wait_for_the_file_operation();

    assert_eq!(
        toast_message(&app).as_deref(),
        Some("Rename stopped after 1 photo")
    );
    assert!(toast_offers_undo(&app));
    assert_eq!(names_in(folder.path()), ["b.jpg", "c.jpg", "trip_a.jpg"]);
    assert_eq!(app.state().photos.image_name(0), "trip_a.jpg");
    undo(&mut app);
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.image_name(0), "a.jpg");
}

#[test]
fn undoing_a_background_move_puts_every_photo_back_in_the_open_folder() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    start_move(&mut app, &destination);
    app.wait_for_the_file_operation();

    undo(&mut app);

    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(destination.path()).is_empty());
    assert_eq!(app.state().photos.image_count(), 3);
}

#[test]
fn undoing_a_background_rename_restores_the_names_in_the_library() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open_with_every_photo_selected(&folder);
    start_rename(&mut app, "trip");
    app.wait_for_the_file_operation();
    let loader_before = Arc::clone(&app.state().loader);

    undo(&mut app);

    assert!(Arc::ptr_eq(&loader_before, &app.state().loader));
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.image_name(0), "a.jpg");
}

fn start_undo(app: &mut Harness) {
    app.command_key('z');
}

#[test]
fn an_undo_shows_its_progress_then_puts_the_photos_back() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    start_move(&mut app, &destination);
    app.wait_for_the_file_operation();
    hold_the_file_operation(&mut app);

    start_undo(&mut app);

    assert!(app.shows_text("Undoing 3 photos"));
    assert!(app.shows_text("0 of 3"));
    assert!(app.shows("batch-progress-cancel"));
    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(destination.path()).is_empty());
    assert_eq!(app.state().photos.photo_count(), 3);
    assert_eq!(toast_message(&app).as_deref(), Some("Undid 3 photos"));
    assert!(!toast_offers_undo(&app));
}

#[test]
fn an_undo_cancelled_before_its_first_photo_changes_nothing_and_can_be_asked_for_again() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    start_move(&mut app, &destination);
    app.wait_for_the_file_operation();
    hold_the_file_operation(&mut app);
    start_undo(&mut app);

    app.click("batch-progress-cancel");
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert_eq!(toast_message(&app).as_deref(), Some("Undo cancelled"));
    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(folder.path()).is_empty());
    undo(&mut app);
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[test]
fn an_undo_stopped_after_some_photos_leaves_the_rest_to_be_undone_again() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    start_move(&mut app, &destination);
    app.wait_for_the_file_operation();
    app.runtime.update(|state, _| {
        let step = state.file_history.take_latest_file_undo().unwrap();
        let outcome = file_ops::undo_photos(&step.photos, stop_after(1));
        let folders_when_asked = state.folder.members.clone();
        state
            .file_operations
            .post()
            .send(FileOperationReport::Undone {
                step,
                folders_when_asked,
                outcome,
            });
    });
    app.wait_for_the_file_operation();

    assert_eq!(
        toast_message(&app).as_deref(),
        Some("Undo stopped after 1 photo")
    );
    assert_eq!(names_in(folder.path()), ["c.jpg"]);
    assert_eq!(app.visible_names(), ["c.jpg"]);
    undo(&mut app);
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(destination.path()).is_empty());
    assert_eq!(app.state().photos.photo_count(), 3);
}

#[test]
fn a_copy_leaves_nothing_to_undo() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    start_copy(&mut app, &destination);
    app.wait_for_the_file_operation();

    start_undo(&mut app);

    assert!(app.state().batch_jobs.is_idle());
    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[test]
fn an_undo_of_a_move_that_finishes_after_the_folder_changed_leaves_the_new_folder_as_it_was() {
    let folder = photo_folder(THREE_PHOTOS);
    let other = photo_folder(&THREE_PHOTOS[..1]);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    start_move(&mut app, &destination);
    app.wait_for_the_file_operation();
    hold_the_file_operation(&mut app);
    start_undo(&mut app);
    switch_to(&mut app, &other);
    let loader_of_the_new_folder = Arc::clone(&app.state().loader);

    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert!(Arc::ptr_eq(&loader_of_the_new_folder, &app.state().loader));
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(names_in(other.path()), ["a.jpg"]);
    assert_eq!(app.state().photos.photo_count(), 1);
}

#[test]
fn an_undo_of_a_rename_that_finishes_after_the_folder_changed_leaves_the_new_folder_as_it_was() {
    let folder = photo_folder(THREE_PHOTOS);
    let other = photo_folder(&THREE_PHOTOS[..1]);
    let mut app = open_with_every_photo_selected(&folder);
    start_rename(&mut app, "trip");
    app.wait_for_the_file_operation();
    hold_the_file_operation(&mut app);
    start_undo(&mut app);
    switch_to(&mut app, &other);
    let loader_of_the_new_folder = Arc::clone(&app.state().loader);

    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert!(Arc::ptr_eq(&loader_of_the_new_folder, &app.state().loader));
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.image_name(0), "a.jpg");
    assert_eq!(app.state().photos.image_count(), 1);
}

#[test]
fn a_move_that_finishes_after_the_folder_changed_leaves_the_new_folder_as_it_was() {
    let folder = photo_folder(THREE_PHOTOS);
    let other = photo_folder(&THREE_PHOTOS[..1]);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_move(&mut app, &destination);
    switch_to(&mut app, &other);
    let loader_of_the_new_folder = Arc::clone(&app.state().loader);

    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert!(Arc::ptr_eq(&loader_of_the_new_folder, &app.state().loader));

    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(names_in(other.path()), ["a.jpg"]);
    assert_eq!(app.state().photos.image_count(), 1);
    assert_eq!(
        app.state().photos.records()[0].path,
        canonical(other.path()).join("a.jpg")
    );
    assert_eq!(toast_message(&app).as_deref(), Some("Moved 3 photos"));
}

#[test]
fn undoing_a_move_that_finished_in_another_folder_still_puts_the_photos_back() {
    let folder = photo_folder(THREE_PHOTOS);
    let other = photo_folder(&THREE_PHOTOS[..1]);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_move(&mut app, &destination);
    switch_to(&mut app, &other);
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    undo(&mut app);

    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(destination.path()).is_empty());
    assert_eq!(app.state().photos.image_count(), 1);
}

#[test]
fn a_rename_that_finishes_after_the_folder_changed_leaves_the_new_folder_as_it_was() {
    let folder = photo_folder(THREE_PHOTOS);
    let other = photo_folder(&THREE_PHOTOS[..1]);
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_rename(&mut app, "trip");
    switch_to(&mut app, &other);
    let loader_of_the_new_folder = Arc::clone(&app.state().loader);

    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();

    assert!(Arc::ptr_eq(&loader_of_the_new_folder, &app.state().loader));

    assert_eq!(
        names_in(folder.path()),
        ["trip.jpg", "trip_1.jpg", "trip_2.jpg"]
    );
    assert_eq!(names_in(other.path()), ["a.jpg"]);
    assert_eq!(app.state().photos.image_name(0), "a.jpg");
    assert_eq!(app.state().photos.image_count(), 1);
}

#[test]
fn a_copy_into_the_folder_the_user_moved_on_to_shows_the_copies() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = photo_folder(&[("d.jpg", "NIKON Z 6", "2026:12:01 10:00:03")]);
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_copy(&mut app, &destination);
    switch_to(&mut app, &destination);
    assert_eq!(app.state().photos.image_count(), 1);

    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    app.wait_for_the_capture_facts();

    assert_eq!(app.state().photos.image_count(), 4);
    assert_eq!(toast_message(&app).as_deref(), Some("Copied 3 photos"));
}

#[test]
fn a_second_file_operation_waits_for_the_first_instead_of_racing_it() {
    let folder = photo_folder(THREE_PHOTOS);
    let first_destination = tempfile::tempdir().unwrap();
    let second_destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_move(&mut app, &first_destination);

    start_copy(&mut app, &second_destination);

    assert_eq!(app.state().batch_jobs.active().len(), 1);
    assert_eq!(
        toast_message(&app).as_deref(),
        Some("Wait for the copy, move or rename in progress to finish")
    );
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    assert!(names_in(second_destination.path()).is_empty());
    assert_eq!(
        names_in(first_destination.path()),
        ["a.jpg", "b.jpg", "c.jpg"]
    );
}

#[test]
fn undo_waits_while_a_file_operation_is_in_progress() {
    let folder = photo_folder(THREE_PHOTOS);
    let first_destination = tempfile::tempdir().unwrap();
    let second_destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    app.runtime.update(|state, _| state.select(0));
    start_move(&mut app, &first_destination);
    app.wait_for_the_file_operation();
    app.command_key('a');
    hold_the_file_operation(&mut app);
    start_copy(&mut app, &second_destination);

    app.command_key('z');

    assert_eq!(names_in(first_destination.path()), ["a.jpg"]);
    assert_eq!(
        toast_message(&app).as_deref(),
        Some("Wait for the copy, move or rename in progress to finish")
    );
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    undo(&mut app);
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[test]
fn a_move_into_a_folder_that_cannot_be_listed_reports_one_failure_and_clears_its_job() {
    let folder = photo_folder(THREE_PHOTOS);
    let missing = canonical(folder.path()).join("gone");
    let mut app = open_with_every_photo_selected(&folder);

    app.runtime
        .update(move |state, _| state.move_selection_to(&missing));
    app.wait_for_the_file_operation();

    assert_eq!(toast_message(&app).as_deref(), Some("Cannot move"));
    assert_eq!(names_in(folder.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.image_count(), 3);
    assert!(app.state().batch_jobs.is_idle());
}

#[test]
fn a_file_operation_in_progress_asks_before_the_window_closes() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);
    start_copy(&mut app, &destination);

    let answer = std::rc::Rc::new(std::cell::Cell::new(rune::CloseResponse::Close));
    let given = answer.clone();
    app.runtime
        .update(move |state, _| given.set(state.ask_before_closing()));
    app.settle();

    assert_ne!(answer.get(), rune::CloseResponse::Close);
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
}
