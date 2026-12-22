use std::path::Path;
use std::time::Duration;

use photorig_core::{Action, Rating};
use photorig_meta::{
    PhotoMetadata, read_photo_metadata, sidecar_capture_time, write_photo_metadata,
};
use rune::{Key, Shell, TextEdit, Tx};

use super::background_file_operations::{
    hold_the_file_operation, names_in, release_the_file_operation, start_copy, start_move,
};
use super::videos::movie_of;
use super::*;
use crate::facts::tests::exif_tiff;
use crate::file_ops::{BatchOutcome, FileOpError, MovedFile};
use crate::metadata::{EditedPhotos, SidecarStore};
use crate::state::{FileOperationReport, Overlay, State, canonical};
use crate::work_gate::WorkGate;

const CAPTURED_AT: &str = "2026:12:01 10:00:00";
const CAPTURED_LATER: &str = "2026:12:01 10:00:01";

fn raw_folder(names: &[&str]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, captured_at) in names.iter().zip([CAPTURED_AT, CAPTURED_LATER]) {
        std::fs::write(
            folder.path().join(name),
            exif_tiff("NIKON Z 6", captured_at, 1),
        )
        .unwrap();
    }
    folder
}

fn caption_beside(raw: &Path, caption: &str) {
    let mut metadata = PhotoMetadata::default();
    metadata.fields.description = Some(caption.to_owned());
    write_photo_metadata(raw, &metadata).unwrap();
}

fn caption_of_file(photo: &Path) -> Option<String> {
    read_photo_metadata(photo).unwrap().fields.description
}

fn rating_of_file(photo: &Path) -> Rating {
    read_photo_metadata(photo).unwrap().rating
}

fn open_at_its_first_photo(folder: &TempDir) -> Harness {
    let mut app = open(folder);
    app.wait_for_the_current_fields();
    app
}

pub(super) fn switch_to(app: &mut Harness, folder: &TempDir) {
    app.runtime
        .update(|state, transaction| state.open_folder(folder.path(), transaction));
    app.wait_until("the folder", |state| {
        let listed = state.photos.records().first();
        listed.is_some_and(|record| record.path.starts_with(canonical(folder.path())))
    });
    app.wait_for_the_current_fields();
    app.wait_for_the_capture_facts();
}

fn wait_until_on_disk(file: &Path) {
    for _ in 0..5_000 {
        if file.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("{} never appeared", file.display());
}

fn rename_selection(state: &mut State, transaction: &mut Tx, template: &str) {
    state.apply(Action::RenameSelection, transaction);
    *state.rename_template_mut().unwrap() = TextEdit::new(template);
    state.apply_rename();
}

fn rate_three(state: &mut State, transaction: &mut Tx) {
    state.apply(Action::Rate3, transaction);
    state.metadata.wait_for_saves();
}

fn shift_by_an_hour(state: &mut State, transaction: &mut Tx) {
    state.apply(Action::ShiftCaptureTime, transaction);
    *state.shift_hours_mut().unwrap() = TextEdit::new("1");
    state.apply_shift_capture_time(transaction);
}

fn wait_for_the_jobs(app: &mut Harness) {
    app.wait_until("the jobs", |state| state.batch_jobs.is_idle());
    app.runtime.state.metadata.wait_for_saves();
}

#[test]
fn a_rating_given_once_the_rename_has_moved_the_files_follows_them() {
    let folder = raw_folder(&["a.NEF"]);
    caption_beside(&folder.path().join("a.NEF"), "Fans arrive");
    let mut app = open_at_its_first_photo(&folder);
    let renamed_sidecar = folder.path().join("final.xmp");

    app.runtime.update(move |state, transaction| {
        rename_selection(state, transaction, "final");
        wait_until_on_disk(&renamed_sidecar);
        rate_three(state, transaction);
    });
    wait_for_the_jobs(&mut app);

    let renamed = folder.path().join("final.NEF");
    assert_eq!(names_in(folder.path()), ["final.NEF", "final.xmp"]);
    assert_eq!(rating_of_file(&renamed), Rating::new(3).unwrap());
    assert_eq!(caption_of_file(&renamed).as_deref(), Some("Fans arrive"));
}

#[test]
fn a_rating_given_once_the_move_has_moved_the_files_follows_them() {
    let folder = raw_folder(&["a.NEF"]);
    caption_beside(&folder.path().join("a.NEF"), "Fans arrive");
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_at_its_first_photo(&folder);
    let target = canonical(destination.path());

    app.runtime.update(move |state, transaction| {
        state.move_selection_to(&target);
        wait_until_on_disk(&target.join("a.xmp"));
        rate_three(state, transaction);
    });
    wait_for_the_jobs(&mut app);

    assert!(names_in(folder.path()).is_empty());
    assert_eq!(
        rating_of_file(&destination.path().join("a.NEF")),
        Rating::new(3).unwrap()
    );
}

#[test]
fn a_photo_first_read_after_its_files_moved_shows_what_they_held() {
    let folder = raw_folder(&["a.NEF", "b.NEF"]);
    caption_beside(&folder.path().join("b.NEF"), "Kickoff");
    let mut app = open_at_its_first_photo(&folder);
    app.command_key('a');
    let last_moved = folder.path().join("final_1.xmp");

    let caption = std::rc::Rc::new(std::cell::RefCell::new(None));
    let read = caption.clone();
    app.runtime.update(move |state, transaction| {
        rename_selection(state, transaction, "final");
        wait_until_on_disk(&last_moved);
        let second = state.photos.records()[1].id;
        state.metadata.forget_what_was_read_of(second);
        let photo = state.open_metadata(1).unwrap();
        *read.borrow_mut() = state.metadata.fields(photo).unwrap().description.clone();
    });
    wait_for_the_jobs(&mut app);

    assert_eq!(caption.borrow().as_deref(), Some("Kickoff"));
}

#[test]
fn an_edit_of_a_photo_the_rename_never_reached_is_saved_under_its_old_name() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    hold_the_file_operation(&mut app);
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));

    app.runtime.update(rate_three);
    let written_while_the_rename_held_it = folder.path().join("a.xmp").exists();
    app.settle();
    app.click("batch-progress-cancel");
    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);

    assert!(!written_while_the_rename_held_it);
    assert_eq!(
        rating_of_file(&folder.path().join("a.NEF")),
        Rating::new(3).unwrap()
    );
}

#[test]
fn a_rating_given_during_a_time_shift_is_written_once_the_shift_is_done() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.runtime
        .update(|state, _| state.capture_time_shifts.hold_the_worker());
    app.runtime.update(shift_by_an_hour);

    app.runtime.update(rate_three);
    let written_while_the_shift_held_it = folder.path().join("a.xmp").exists();
    app.runtime
        .update(|state, _| state.capture_time_shifts.release_the_worker());
    wait_for_the_jobs(&mut app);

    let raw = folder.path().join("a.NEF");
    assert!(!written_while_the_shift_held_it);
    assert_eq!(rating_of_file(&raw), Rating::new(3).unwrap());
    let shifted = sidecar_capture_time(&raw).unwrap().to_string();
    assert_eq!(shifted, "2026-12-01 11:00:00");
}

#[test]
fn a_date_typed_during_a_time_shift_is_the_one_shown_once_it_is_done() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.runtime
        .update(|state, _| state.capture_time_shifts.hold_the_worker());
    app.runtime.update(shift_by_an_hour);

    app.runtime.update(|state, _| {
        let photo = state.current_photo().unwrap();
        let fields = state.metadata.unsaved_fields_mut(photo).unwrap();
        fields.date_created = Some("2026-12-24".to_owned());
        state.metadata.commit_unsaved_fields(photo);
        state.metadata.wait_for_saves();
    });
    app.runtime
        .update(|state, _| state.capture_time_shifts.release_the_worker());
    wait_for_the_jobs(&mut app);

    let raw = folder.path().join("a.NEF");
    let on_disk = read_photo_metadata(&raw).unwrap().fields.date_created;
    let shown = app.state().current_fields().unwrap().date_created.clone();
    assert_eq!(on_disk.as_deref(), Some("2026-12-24"));
    assert_eq!(shown.as_deref(), Some("2026-12-24"));
}

#[test]
fn a_date_still_being_typed_when_a_time_shift_ends_is_kept() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.runtime
        .update(|state, _| state.capture_time_shifts.hold_the_worker());
    app.runtime.update(shift_by_an_hour);
    app.runtime.update(|state, _| {
        let photo = state.current_photo().unwrap();
        let fields = state.metadata.unsaved_fields_mut(photo).unwrap();
        fields.date_created = Some("2026-12-24".to_owned());
    });

    app.runtime
        .update(|state, _| state.capture_time_shifts.release_the_worker());
    wait_for_the_jobs(&mut app);
    app.runtime.update(|state, _| {
        let photo = state.current_photo().unwrap();
        state.metadata.commit_unsaved_fields(photo);
        state.metadata.wait_for_saves();
    });

    let raw = folder.path().join("a.NEF");
    let on_disk = read_photo_metadata(&raw).unwrap().fields.date_created;
    assert_eq!(on_disk.as_deref(), Some("2026-12-24"));
}

#[test]
fn a_rating_given_while_photos_are_trashed_leaves_no_sidecar_behind() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.runtime.update(|state, transaction| {
        state.open_delete_confirmation();
        state.confirm_delete(transaction);
    });
    app.settle();
    let request = app.runtime.take_trash_requests().remove(0);

    app.runtime.update(rate_three);
    for trashed in &request.paths {
        std::fs::remove_file(trashed).unwrap();
    }
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();
    wait_for_the_jobs(&mut app);

    assert!(names_in(folder.path()).is_empty());
}

#[test]
fn a_rename_that_panics_saves_the_held_edits_and_lets_the_next_operation_start() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    hold_the_file_operation(&mut app);
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));
    app.runtime.update(rate_three);
    let added = exif_tiff("NIKON Z 6", CAPTURED_LATER, 1);
    std::fs::write(folder.path().join("b.NEF"), added).unwrap();

    app.runtime
        .update(|state, _| state.file_operations.release_workers_into_a_panic());
    wait_for_the_jobs(&mut app);

    assert_eq!(
        rating_of_file(&folder.path().join("a.NEF")),
        Rating::new(3).unwrap()
    );
    app.wait_until("the refresh", |state| {
        !state.refresh.is_refreshing_folder() && state.photos.photo_count() == 2
    });
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));
    wait_for_the_jobs(&mut app);
    assert!(folder.path().join("final.NEF").exists());
}

#[test]
fn a_time_shift_that_panics_saves_the_held_edits_and_lets_the_next_operation_start() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.runtime
        .update(|state, _| state.capture_time_shifts.hold_the_worker());
    app.runtime.update(shift_by_an_hour);
    app.runtime.update(rate_three);

    app.runtime
        .update(|state, _| state.capture_time_shifts.release_the_worker_into_a_panic());
    wait_for_the_jobs(&mut app);

    assert_eq!(
        rating_of_file(&folder.path().join("a.NEF")),
        Rating::new(3).unwrap()
    );
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));
    wait_for_the_jobs(&mut app);
    assert!(folder.path().join("final.NEF").exists());
}

#[test]
fn only_one_operation_at_a_time_works_on_the_photos() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    hold_the_file_operation(&mut app);
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));

    app.runtime.update(|state, transaction| {
        state.open_delete_confirmation();
        state.confirm_delete(transaction);
        shift_by_an_hour(state, transaction);
    });
    app.settle();

    assert!(app.runtime.take_trash_requests().is_empty());
    assert!(matches!(app.state().overlay.top, Overlay::ShiftTime(_)));
    assert!(!folder.path().join("a.xmp").exists());
    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);
}

#[test]
fn quitting_while_a_rename_runs_saves_the_edits_before_closing() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    hold_the_file_operation(&mut app);
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));
    app.press(Key::Text("3".into()));
    app.runtime.update(|state, _| {
        state.ask_before_closing();
    });
    app.settle();

    app.click("quit");
    let closed_before_the_rename_ended = app.runtime.take_shell_request();
    app.command_key('i');
    app.type_text("Fans arrive");
    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);

    assert_eq!(closed_before_the_rename_ended, None);
    assert_eq!(app.runtime.take_shell_request(), Some(Shell::Close));
    let raw = folder.path().join("a.NEF");
    assert_eq!(rating_of_file(&raw), Rating::new(3).unwrap());
    assert_eq!(caption_of_file(&raw).as_deref(), Some("Fans arrive"));
}

#[test]
fn quitting_asks_again_when_an_edit_held_by_the_rename_cannot_be_saved() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", CAPTURED_AT)]);
    let mut app = open_at_its_first_photo(&folder);
    hold_the_file_operation(&mut app);
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));
    app.press(Key::Text("3".into()));
    app.runtime.update(|state, _| {
        state.ask_before_closing();
    });
    app.settle();
    app.click("quit");

    std::fs::write(folder.path().join("a.jpg"), b"no jpeg any more").unwrap();
    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);

    assert_eq!(app.runtime.take_shell_request(), None);
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));
}

#[test]
fn a_copy_holds_the_caption_still_being_typed() {
    let folder = raw_folder(&["a.NEF"]);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open_at_its_first_photo(&folder);
    app.command_key('i');
    app.type_text("Fans arrive");

    start_copy(&mut app, &destination);
    wait_for_the_jobs(&mut app);

    let copied = destination.path().join("a.NEF");
    assert_eq!(caption_of_file(&copied).as_deref(), Some("Fans arrive"));
}

#[test]
fn a_copy_into_the_open_folder_keeps_the_caption_being_typed() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    hold_the_file_operation(&mut app);
    start_copy(&mut app, &folder);
    app.command_key('i');
    app.type_text("Fans arrive");

    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);
    app.press(Key::Escape);
    app.runtime.state.metadata.wait_for_saves();

    let raw = folder.path().join("a.NEF");
    assert_eq!(caption_of_file(&raw).as_deref(), Some("Fans arrive"));
}

fn start_shift_and_wait(app: &mut Harness) {
    app.runtime.update(shift_by_an_hour);
    wait_for_the_jobs(app);
}

#[test]
fn a_time_shift_undo_keeps_the_files_it_could_not_rewrite_for_the_next_undo() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", CAPTURED_AT),
        ("b.jpg", "NIKON Z 6", CAPTURED_LATER),
    ]);
    let mut app = open(&folder);
    app.command_key('a');
    start_shift_and_wait(&mut app);
    let second = folder.path().join("b.jpg");
    let shifted = std::fs::read(&second).unwrap();
    std::fs::write(&second, b"no jpeg any more").unwrap();
    let shown_time = |app: &Harness, index: usize| {
        let captured = app.state().photos.records()[index].capture_time.unwrap();
        captured.to_string()
    };

    app.command_key('z');
    wait_for_the_jobs(&mut app);

    assert_eq!(shown_time(&app, 0), "2026-12-01 10:00:00");
    assert_eq!(shown_time(&app, 1), "2026-12-01 11:00:01");
    std::fs::write(&second, shifted).unwrap();
    app.command_key('z');
    wait_for_the_jobs(&mut app);
    assert_eq!(shown_time(&app, 1), "2026-12-01 10:00:01");
}

#[test]
fn a_refresh_that_listed_the_folder_before_a_rename_lists_no_photo_twice() {
    let folder = raw_folder(&["a.NEF", "b.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.command_key('a');

    app.runtime.update(|state, transaction| {
        state.refresh_folder();
        std::thread::sleep(Duration::from_millis(300));
        rename_selection(state, transaction, "final");
        state.finish_the_file_operation_in_place(transaction);
    });
    app.wait_until("the refresh", |state| !state.refresh.is_refreshing_folder());

    assert_eq!(app.visible_names(), ["final.NEF", "final_1.NEF"]);
}

#[test]
fn a_refresh_asked_for_during_a_rename_happens_after_it() {
    let folder = raw_folder(&["a.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    let renamed = folder.path().join("final.NEF");
    let added = folder.path().join("b.NEF");

    app.runtime.update(move |state, transaction| {
        rename_selection(state, transaction, "final");
        wait_until_on_disk(&renamed);
        std::fs::write(added, exif_tiff("NIKON Z 6", CAPTURED_LATER, 1)).unwrap();
        state.refresh_folder();
        std::thread::sleep(Duration::from_millis(300));
        state.apply_refresh_messages(transaction);
    });
    wait_for_the_jobs(&mut app);
    app.wait_until("the refresh", |state| {
        !state.refresh.is_refreshing_folder() && state.photos.photo_count() == 2
    });

    assert_eq!(app.visible_names(), ["final.NEF", "b.NEF"]);
    assert_eq!(app.state().photos.image_count(), 2);
}

fn rate_the_second_photo_on_disk_while_away(folder: &TempDir) {
    let metadata = PhotoMetadata {
        rating: Rating::new(3).unwrap(),
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&folder.path().join("b.NEF"), &metadata).unwrap();
}

fn hold_the_away_check(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.away_check.hold_the_worker());
}

fn release_the_away_check_and_expect_both_photos_read_as_they_are(
    app: &mut Harness,
    folder: &TempDir,
) {
    app.runtime
        .update(|state, _| state.away_check.release_the_worker());
    app.wait_until("the rating made while away", |state| {
        state.photos.records()[1].rating == Rating::new(3).unwrap()
    });
    let renamed = std::fs::metadata(folder.path().join("final.NEF")).unwrap();
    assert_eq!(app.state().photos.records()[0].file_size, renamed.len());
    assert_eq!(app.visible_names(), ["final.NEF", "b.NEF"]);
}

#[test]
fn a_rename_that_overtakes_the_check_for_changes_made_while_away_loses_none() {
    let folder = raw_folder(&["a.NEF", "b.NEF"]);
    let other = raw_folder(&["c.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.wait_for_the_capture_facts();
    switch_to(&mut app, &other);
    rate_the_second_photo_on_disk_while_away(&folder);
    hold_the_away_check(&mut app);
    switch_to(&mut app, &folder);

    app.runtime.update(|state, transaction| {
        rename_selection(state, transaction, "final");
        state.finish_the_file_operation_in_place(transaction);
    });

    release_the_away_check_and_expect_both_photos_read_as_they_are(&mut app, &folder);
}

#[test]
fn a_folder_come_back_to_during_its_rename_is_checked_for_changes_afterwards() {
    let folder = raw_folder(&["a.NEF", "b.NEF"]);
    let other = raw_folder(&["c.NEF"]);
    let mut app = open_at_its_first_photo(&folder);
    app.wait_for_the_capture_facts();
    hold_the_file_operation(&mut app);
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));
    switch_to(&mut app, &other);
    rate_the_second_photo_on_disk_while_away(&folder);
    hold_the_away_check(&mut app);
    switch_to(&mut app, &folder);

    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);

    release_the_away_check_and_expect_both_photos_read_as_they_are(&mut app, &folder);
}

#[test]
fn a_refresh_that_arrives_while_a_field_is_typed_in_keeps_the_typing() {
    let folder = raw_folder(&["a.NEF"]);
    let slow_disk = WorkGate::default();
    let mut app = open(&folder);
    app.runtime.state.metadata =
        EditedPhotos::new(SidecarStore::with_write_gate(slow_disk.clone()));
    app.command_key('i');
    app.type_text("Fans");
    slow_disk.hold();
    app.runtime.update(|state, _| state.refresh_folder());
    app.type_text(" arrive");

    slow_disk.release();
    app.wait_until("the refresh", |state| !state.refresh.is_refreshing_folder());
    app.press(Key::Escape);
    app.runtime.state.metadata.wait_for_saves();

    let raw = folder.path().join("a.NEF");
    assert_eq!(caption_of_file(&raw).as_deref(), Some("Fans arrive"));
}

#[test]
fn a_rename_that_left_a_companion_behind_lists_the_photo_where_its_files_are() {
    let folder = photo_folder(&[("a.JPG", "NIKON Z 6", CAPTURED_AT)]);
    let raw = exif_tiff("NIKON Z 6", CAPTURED_AT, 1);
    std::fs::write(folder.path().join("a.NEF"), raw).unwrap();
    let mut app = open_at_its_first_photo(&folder);
    let primary = canonical(folder.path()).join("a.NEF");
    let before = canonical(folder.path()).join("a.JPG");
    let after = canonical(folder.path()).join("final.JPG");
    hold_the_file_operation(&mut app);
    app.runtime
        .update(|state, transaction| rename_selection(state, transaction, "final"));
    std::fs::rename(&before, &after).unwrap();
    let stranded = vec![MovedFile {
        from: before.clone(),
        to: after.clone(),
    }];

    app.runtime.update(move |state, _| {
        let failure = FileOpError::PartlyMoved {
            cause: Box::new(FileOpError::NameTakenMeanwhile { path: before }),
            stranded,
        };
        let folders_when_asked = state.folder.members.clone();
        state
            .file_operations
            .post()
            .send(FileOperationReport::Renamed {
                folders_when_asked,
                outcome: BatchOutcome {
                    failures: vec![failure],
                    ..BatchOutcome::default()
                },
            });
    });
    app.settle();

    let listed = &app.state().photos.records()[0];
    assert_eq!(listed.path, primary);
    assert_eq!(listed.companion, Some(after));
    let shown = app.state().notices.toast().unwrap().detail.clone().unwrap();
    assert!(shown.contains("final.JPG"), "{shown}");
    app.click("batch-progress-cancel");
    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);
}

fn open_a_lone_video() -> (TempDir, Harness) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("clip.MOV"), movie_of(75)).unwrap();
    let app = open_listed_folder(&folder, 1);
    (folder, app)
}

#[test]
fn a_rating_given_while_a_video_moves_waits_and_follows_it() {
    let (folder, mut app) = open_a_lone_video();
    let destination = tempfile::tempdir().unwrap();
    hold_the_file_operation(&mut app);
    start_move(&mut app, &destination);

    app.runtime.update(rate_three);
    assert_eq!(names_in(folder.path()), ["clip.MOV"]);
    release_the_file_operation(&mut app);
    wait_for_the_jobs(&mut app);

    assert!(names_in(folder.path()).is_empty());
    assert_eq!(names_in(destination.path()), ["clip.MOV", "clip.xmp"]);
    assert_eq!(
        rating_of_file(&destination.path().join("clip.MOV")),
        Rating::new(3).unwrap()
    );
}

#[test]
fn a_rating_given_while_a_video_is_trashed_waits_and_leaves_no_sidecar_behind() {
    let (folder, mut app) = open_a_lone_video();
    app.runtime.update(|state, transaction| {
        state.open_delete_confirmation();
        state.confirm_delete(transaction);
    });
    app.settle();
    let request = app.runtime.take_trash_requests().remove(0);

    app.runtime.update(rate_three);
    assert_eq!(names_in(folder.path()), ["clip.MOV"]);
    for trashed in &request.paths {
        std::fs::remove_file(trashed).unwrap();
    }
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();
    wait_for_the_jobs(&mut app);

    assert!(names_in(folder.path()).is_empty());
}
