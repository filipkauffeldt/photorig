use rune::CloseResponse;

use super::*;
use crate::state::{JobProgress, Overlay};

const PHOTO_COUNT: usize = 12;
const LONG_ENOUGH_TO_SHOW: f64 = 1.1;

fn folder_of(photo_count: usize) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..photo_count {
        let taken = format!("2026:12:01 10:00:{number:02}");
        let jpeg = jpeg_taken_with("NIKON Z 6", &taken, 1);
        std::fs::write(folder.path().join(format!("p{number:03}.jpg")), jpeg).unwrap();
    }
    folder
}

fn app_that_has_read(read_count: usize, folder: &TempDir) -> Harness {
    let mut app = open(&folder_of(1));
    app.runtime
        .update(|state, _| state.photos.scan_gate.hold_after(read_count));
    app.switch_and_wait_until_read(folder, read_count);
    app
}

impl Harness {
    fn switch_and_wait_until_read(&mut self, folder: &TempDir, read_count: usize) {
        self.runtime
            .update(|state, transaction| state.open_folder(folder.path(), transaction));
        self.wait_until("the photos let through", |state| {
            let dated = (state.photos.records().iter())
                .filter(|record| record.capture_time.is_some())
                .count();
            state.photos.image_count() == PHOTO_COUNT && dated == read_count
        });
    }

    fn read_the_rest(&mut self) {
        self.runtime
            .update(|state, _| state.photos.scan_gate.release());
        self.wait_until("every photo", |state| state.photos.has_read_every_photo());
        self.settle();
    }

    fn pass(&mut self, seconds: f64) {
        self.runtime.frame(seconds);
        self.settle();
    }
}

#[test]
fn a_slow_read_shows_its_progress_until_every_photo_is_read() {
    let folder = folder_of(PHOTO_COUNT);
    let mut app = app_that_has_read(5, &folder);

    app.pass(LONG_ENOUGH_TO_SHOW);

    assert!(app.shows("batch-progress"));
    assert!(app.shows_text("Reading") && app.shows_text("5 of 12"));
    assert!(!app.shows("batch-progress-cancel"));
    app.read_the_rest();
    assert!(!app.shows("batch-progress"));
}

#[test]
fn the_next_folder_shows_its_progress_only_once_it_is_slow_too() {
    let folder = folder_of(PHOTO_COUNT);
    let mut app = app_that_has_read(5, &folder);
    app.pass(LONG_ENOUGH_TO_SHOW);
    let next = folder_of(PHOTO_COUNT + 1);

    app.runtime
        .update(|state, transaction| state.open_folder(next.path(), transaction));
    app.wait_until("the next folder", |state| {
        state.photos.image_count() == PHOTO_COUNT + 1
    });

    assert!(!app.shows("batch-progress"));
    app.pass(LONG_ENOUGH_TO_SHOW);
    assert!(app.shows_text("0 of 13"));
    app.read_the_rest();
}

#[test]
fn coming_back_to_a_part_read_folder_goes_on_from_where_it_was() {
    let folder = folder_of(PHOTO_COUNT);
    let mut app = app_that_has_read(5, &folder);
    let other = folder_of(1);
    app.runtime
        .update(|state, transaction| state.open_folder(other.path(), transaction));
    app.wait_until("the other folder", |state| state.photos.image_count() == 1);

    app.switch_and_wait_until_read(&folder, 5);
    app.pass(LONG_ENOUGH_TO_SHOW);

    assert!(app.shows_text("5 of 12"));
    app.read_the_rest();
}

#[test]
fn an_export_goes_before_the_reading() {
    let folder = folder_of(PHOTO_COUNT);
    let mut app = app_that_has_read(5, &folder);
    app.pass(LONG_ENOUGH_TO_SHOW);

    let mut export = None;
    app.runtime.update(|state, _| {
        let progress = JobProgress::Determinate { done: 0, total: 3 };
        export = Some(state.batch_jobs.start("Exporting", progress, true));
    });
    app.settle();

    assert!(app.shows_text("Exporting") && app.shows_text("+1"));
    assert!(!app.shows_text("Reading"));
    drop(export);
    app.read_the_rest();
}

#[test]
fn closing_while_photos_are_read_does_not_ask() {
    let folder = folder_of(PHOTO_COUNT);
    let mut app = app_that_has_read(5, &folder);
    app.pass(LONG_ENOUGH_TO_SHOW);
    assert!(app.shows_text("Reading"));

    let mut answer = None;
    app.runtime
        .update(|state, _| answer = Some(state.ask_before_closing()));

    assert!(matches!(answer, Some(CloseResponse::Close)));
    assert!(!matches!(
        app.state().overlay.top,
        Overlay::QuitConfirmation
    ));
    app.read_the_rest();
}

#[test]
fn a_filter_without_matches_says_so_only_for_now_while_photos_are_read() {
    let folder = folder_of(PHOTO_COUNT);
    let mut app = app_that_has_read(5, &folder);

    app.runtime.update(|state, transaction| {
        state.change_mark_filter(|marks| marks.toggle_at_least(3), transaction);
    });
    app.settle();

    assert!(app.shows_text("No matches yet"));
    app.read_the_rest();
    assert!(app.shows_text("No images"));
}
