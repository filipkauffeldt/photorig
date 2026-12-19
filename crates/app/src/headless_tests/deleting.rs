use std::path::Path;
use std::sync::Arc;

use photorig_core::Action;
use rune::{TrashError, TrashFailure, TrashRequest};

use super::*;

const COMPANION_EXTENSIONS: [&str; 4] = ["NEF", "jpg", "WAV", "xmp"];

fn photos_with_companions(bases: &[&str]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for base in bases {
        for extension in COMPANION_EXTENSIONS {
            let content: &[u8] = if extension == "xmp" {
                b"<x:xmpmeta/>"
            } else {
                b"bytes"
            };
            std::fs::write(folder.path().join(format!("{base}.{extension}")), content).unwrap();
        }
    }
    folder
}

fn open_listing(folder: &TempDir, photo_count: usize) -> Harness {
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });
    app.wait_until("the photos are listed", |state| {
        state.photos.image_count() == photo_count
    });
    app
}

fn select_all_and_confirm_delete(app: &mut Harness) {
    app.command_key('a');
    app.runtime.update(|state, transaction| {
        state.apply(Action::DeleteSelection, transaction);
    });
    app.press(Key::Enter);
}

fn only_trash_request(app: &mut Harness) -> TrashRequest {
    let mut requests = app.runtime.take_trash_requests();
    assert_eq!(requests.len(), 1);
    requests.remove(0)
}

fn file_names(paths: &[PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = paths
        .iter()
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    names
}

fn remove_from_disk(paths: &[PathBuf]) {
    for path in paths {
        std::fs::remove_file(path).unwrap();
    }
}

fn exists(folder: &Path, name: &str) -> bool {
    folder.join(name).exists()
}

fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

#[test]
fn deleting_photos_trashes_each_with_its_companions_then_reloads_without_them() {
    let folder = photos_with_companions(&["a", "b"]);
    let mut app = open_listing(&folder, 2);

    select_all_and_confirm_delete(&mut app);

    let request = only_trash_request(&mut app);
    assert_eq!(
        file_names(&request.paths),
        [
            "a.NEF", "a.WAV", "a.jpg", "a.xmp", "b.NEF", "b.WAV", "b.jpg", "b.xmp"
        ]
    );
    assert_eq!(app.state().photos.image_count(), 2);
    remove_from_disk(&request.paths);
    assert!(app.runtime.complete_trash(request.id, Ok(())));
    app.settle();
    assert_eq!(app.state().photos.photo_count(), 0);
    assert_eq!(toast_message(&app).as_deref(), Some("Deleted 2 photos"));
}

#[test]
fn a_photo_that_fails_to_trash_stays_while_the_others_are_deleted_and_the_failure_is_reported() {
    let folder = photos_with_companions(&["a", "b"]);
    let mut app = open_listing(&folder, 2);
    select_all_and_confirm_delete(&mut app);
    let request = only_trash_request(&mut app);
    let (stuck, trashed): (Vec<PathBuf>, Vec<PathBuf>) = request
        .paths
        .iter()
        .cloned()
        .partition(|path| path.ends_with("a.NEF"));
    remove_from_disk(&trashed);

    app.runtime.complete_trash(
        request.id,
        Err(TrashError::Batch {
            succeeded: trashed,
            failed: vec![TrashFailure {
                path: stuck[0].clone(),
                reason: "locked".into(),
            }],
        }),
    );
    app.settle();

    assert!(exists(folder.path(), "a.NEF"));
    assert!(!exists(folder.path(), "b.NEF"));
    assert_eq!(app.state().photos.photo_count(), 1);
    assert_eq!(app.visible_names(), ["a.NEF"]);
    assert_eq!(toast_message(&app).as_deref(), Some("Cannot delete"));
    let detail = app.state().notices.toast().unwrap().detail.clone();
    assert!(detail.unwrap().contains("locked"));
}

#[test]
fn a_delete_that_fails_as_a_whole_reports_the_failure_and_keeps_every_photo() {
    let folder = photos_with_companions(&["a", "b"]);
    let mut app = open_listing(&folder, 2);
    select_all_and_confirm_delete(&mut app);
    let request = only_trash_request(&mut app);

    app.runtime.complete_trash(
        request.id,
        Err(TrashError::Failed("no trash folder".into())),
    );
    app.settle();

    assert_eq!(app.state().photos.image_count(), 2);
    assert_eq!(toast_message(&app).as_deref(), Some("Cannot delete"));
}

#[test]
fn a_photo_whose_sidecar_fails_to_trash_still_leaves_the_listing_once_its_raw_is_gone() {
    let folder = photos_with_companions(&["a"]);
    let mut app = open_listing(&folder, 1);
    select_all_and_confirm_delete(&mut app);
    let request = only_trash_request(&mut app);
    let (stuck, trashed): (Vec<PathBuf>, Vec<PathBuf>) = request
        .paths
        .iter()
        .cloned()
        .partition(|path| path.ends_with("a.xmp"));
    remove_from_disk(&trashed);

    app.runtime.complete_trash(
        request.id,
        Err(TrashError::Batch {
            succeeded: trashed,
            failed: vec![TrashFailure {
                path: stuck[0].clone(),
                reason: "locked".into(),
            }],
        }),
    );
    app.settle();

    assert!(!exists(folder.path(), "a.NEF"));
    assert_eq!(app.state().photos.photo_count(), 0);
    assert_eq!(toast_message(&app).as_deref(), Some("Cannot delete"));
}

#[test]
fn a_folder_opened_while_the_trash_is_working_is_not_reloaded() {
    let shoot = photos_with_companions(&["a", "b"]);
    let elsewhere = photos_with_companions(&["c"]);
    let mut app = open_listing(&shoot, 2);
    select_all_and_confirm_delete(&mut app);
    let request = only_trash_request(&mut app);
    app.runtime.update(|state, transaction| {
        state.open_folder(elsewhere.path(), transaction);
    });
    app.wait_until("the other folder is listed", |state| {
        state.photos.image_count() == 1
    });
    remove_from_disk(&request.paths);
    std::fs::write(elsewhere.path().join("d.NEF"), b"bytes").unwrap();

    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();

    assert_eq!(app.visible_names(), ["c.NEF"]);
    assert_eq!(toast_message(&app).as_deref(), Some("Deleted 2 photos"));
}

#[test]
fn a_delete_shows_a_progress_job_that_cannot_be_cancelled_until_the_trash_answers() {
    let folder = photos_with_companions(&["a", "b"]);
    let mut app = open_listing(&folder, 2);

    select_all_and_confirm_delete(&mut app);

    let job = app
        .state()
        .batch_jobs
        .primary()
        .expect("the delete is running");
    assert_eq!(job.label, "Deleting 2 photos");
    assert_eq!(job.progress, crate::state::JobProgress::Indeterminate);
    assert!(!job.cancellable);
    assert!(app.shows("batch-progress"));
    let request = only_trash_request(&mut app);
    remove_from_disk(&request.paths);
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();
    assert!(app.state().batch_jobs.is_idle());
    assert!(!app.shows("batch-progress"));
}

#[test]
fn a_delete_that_fails_still_clears_its_job() {
    let folder = photos_with_companions(&["a"]);
    let mut app = open_listing(&folder, 1);
    select_all_and_confirm_delete(&mut app);
    assert_eq!(
        app.state()
            .batch_jobs
            .primary()
            .map(|job| job.label.as_str()),
        Some("Deleting 1 photo")
    );
    let request = only_trash_request(&mut app);

    app.runtime.complete_trash(
        request.id,
        Err(TrashError::Failed("no trash folder".into())),
    );
    app.settle();

    assert!(app.state().batch_jobs.is_idle());
}

const THREE_JPEGS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
];

fn delete_the_first_photo_and_finish_the_trash(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.select(0);
        state.apply(Action::DeleteSelection, transaction);
    });
    app.press(Key::Enter);
    let request = only_trash_request(app);
    remove_from_disk(&request.paths);
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();
}

#[test]
fn deleting_a_photo_keeps_the_loader_and_the_pictures_of_the_photos_that_stay() {
    let folder = photo_folder(THREE_JPEGS);
    let mut app = open(&folder);
    app.wait_for_the_decoded_thumbnails();
    let loader_before = Arc::clone(&app.state().loader);

    delete_the_first_photo_and_finish_the_trash(&mut app);

    assert!(Arc::ptr_eq(&loader_before, &app.state().loader));
    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg"]);
    assert!(app.state().thumbnails.decoded(1).is_some());
    assert!(app.state().thumbnails.decoded(2).is_some());
    assert!(app.state().thumbnails.decoded(0).is_none());
}

#[test]
fn deleting_the_photo_under_the_cursor_moves_the_cursor_to_a_photo_that_stays() {
    let folder = photo_folder(THREE_JPEGS);
    let mut app = open(&folder);

    delete_the_first_photo_and_finish_the_trash(&mut app);

    let cursor = app.state().browsing.cursor();
    assert_eq!(app.state().photos.image_name(cursor), "b.jpg");
    assert!(app.state().browsing.selection().contains(cursor));
}

#[test]
fn a_photo_whose_companion_alone_fails_to_trash_stays_without_that_companion() {
    let folder = photos_with_companions(&["a"]);
    let mut app = open_listing(&folder, 1);
    select_all_and_confirm_delete(&mut app);
    let request = only_trash_request(&mut app);
    let (stuck, trashed): (Vec<PathBuf>, Vec<PathBuf>) = request
        .paths
        .iter()
        .cloned()
        .partition(|path| path.ends_with("a.NEF"));
    let trashed: Vec<PathBuf> = trashed
        .into_iter()
        .filter(|path| !path.ends_with("a.xmp"))
        .collect();
    remove_from_disk(&trashed);

    app.runtime.complete_trash(
        request.id,
        Err(TrashError::Batch {
            succeeded: trashed,
            failed: vec![TrashFailure {
                path: stuck[0].clone(),
                reason: "locked".into(),
            }],
        }),
    );
    app.settle();

    let record = &app.state().photos.records()[0];
    assert_eq!(app.state().photos.photo_count(), 1);
    assert_eq!(record.companion, None);
    assert_eq!(record.voice_memo, None);
}
