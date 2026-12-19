use std::path::Path;

use photorig_core::Action;
use rune::TextEdit;

use super::*;
use crate::library;
use crate::state::{Overlay, canonical};

const THREE_PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
];

fn names_in(folder: &Path) -> Vec<String> {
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

fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

fn toast_offers_undo(app: &Harness) -> bool {
    (app.state().notices.toast()).is_some_and(|toast| toast.undo.is_some())
}

fn hold_the_file_operation(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.file_operations.hold_workers());
}

fn release_the_file_operation(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.file_operations.release_workers());
}

fn start_copy(app: &mut Harness, destination: &TempDir) {
    let destination = canonical(destination.path());
    app.runtime
        .update(move |state, _| state.copy_selection_to(&destination));
    app.settle();
}

fn start_move(app: &mut Harness, destination: &TempDir) {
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

#[test]
fn a_copy_shows_its_progress_in_the_footer_and_leaves_the_originals_alone() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);

    start_copy(&mut app, &destination);

    assert!(app.shows_text(&format!("Copying to {}", folder_name(&destination))));
    assert!(app.shows_text("0 / 3"));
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
    assert!(app.shows_text("0 / 3"));
    assert_eq!(app.state().photos.image_count(), 3);
    release_the_file_operation(&mut app);
    app.wait_for_the_file_operation();
    assert_eq!(names_in(destination.path()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(names_in(folder.path()).is_empty());
    assert_eq!(app.state().photos.image_count(), 0);
    assert_eq!(toast_message(&app).as_deref(), Some("Moved 3 photos"));
    assert!(toast_offers_undo(&app));
}

#[test]
fn a_rename_shows_its_progress_then_the_new_names_in_the_library() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open_with_every_photo_selected(&folder);
    hold_the_file_operation(&mut app);

    start_rename(&mut app, "trip");

    assert!(app.shows_text("Renaming 3 photos"));
    assert!(app.shows_text("0 / 3"));
    assert!(matches!(app.state().overlay, Overlay::None));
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
