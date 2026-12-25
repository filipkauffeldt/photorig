use std::cell::{Cell, RefCell};
use std::rc::Rc;

use photorig_core::CardId;
use rune::{CloseResponse, Key};

use super::*;
use crate::facts::tests::jpeg_taken_with;
use crate::ingest::{CardRun, Media};
use crate::metadata::SaveCheck;
use crate::state::{BatchJobHandle, JobProgress, Overlay};
use crate::upload::work::{ExportEntry, ExportRequest, run_export, run_export_writing_with};

fn determinate(total: usize) -> JobProgress {
    JobProgress::Determinate { done: 0, total }
}

fn start_job(
    app: &mut Harness,
    label: &'static str,
    progress: JobProgress,
    cancellable: bool,
) -> BatchJobHandle {
    let started = Rc::new(RefCell::new(None));
    let slot = started.clone();
    app.runtime.update(move |state, _| {
        *slot.borrow_mut() = Some(state.batch_jobs.start(label, progress, cancellable));
    });
    app.settle();
    started.take().expect("the job started")
}

fn exporting(app: &mut Harness, total: usize) -> BatchJobHandle {
    start_job(app, "Exporting to Finals", determinate(total), true)
}

fn first_job_number(app: &Harness) -> u64 {
    app.state()
        .batch_jobs
        .primary()
        .expect("a job is running")
        .id
        .number()
}

fn close_response(app: &mut Harness) -> CloseResponse {
    let answer = Rc::new(Cell::new(CloseResponse::Close));
    let given = answer.clone();
    app.runtime
        .update(move |state, _| given.set(state.ask_before_closing()));
    app.settle();
    answer.get()
}

fn overlaps(first: [f32; 4], second: [f32; 4]) -> bool {
    first[0] < second[0] + second[2]
        && second[0] < first[0] + first[2]
        && first[1] < second[1] + second[3]
        && second[1] < first[1] + first[3]
}

#[test]
fn the_footer_has_no_progress_slot_while_nothing_runs() {
    let app = synthetic(3);

    assert!(!app.shows("batch-progress"));
    assert!(!app.shows("batch-progress-cancel"));
}

#[test]
fn a_running_job_shows_its_label_counter_and_a_cancel_button_in_the_footer() {
    let mut app = synthetic(3);
    let job = exporting(&mut app, 240);

    job.advance(42, Some("_DSC8341.JPG".into()));
    app.settle();

    assert!(app.shows("batch-progress"));
    assert!(app.shows_text("Exporting to Finals"));
    assert!(app.shows_text("42 of 240"));
    assert!(app.shows("batch-progress-cancel"));
    assert!(!app.shows("batch-progress-extra"));
}

#[test]
fn a_job_without_a_total_shows_no_counter() {
    let mut app = synthetic(3);
    let _deleting = start_job(
        &mut app,
        "Deleting 3 photos",
        JobProgress::Indeterminate,
        false,
    );

    assert!(app.shows_text("Deleting 3 photos"));
    assert!(!app.shows("batch-progress-counter"));
    assert!(!app.shows("batch-progress-cancel"));
}

#[test]
fn clicking_the_progress_slot_opens_the_popover_and_escape_closes_it() {
    let mut app = synthetic(3);
    let _job = exporting(&mut app, 10);

    app.click("batch-progress");

    assert!(matches!(app.state().overlay.top, Overlay::BatchJobs));
    assert!(app.shows("batch-jobs-popover"));
    app.press(Key::Escape);
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(!app.shows("batch-jobs-popover"));
}

#[test]
fn clicking_outside_the_popover_closes_it() {
    let mut app = synthetic(3);
    let _job = exporting(&mut app, 10);
    app.click("batch-progress");

    app.click_at((700.0, 300.0));

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn clicking_the_progress_slot_again_closes_the_popover() {
    let mut app = synthetic(3);
    let _job = exporting(&mut app, 10);
    app.click("batch-progress");

    app.click("batch-progress");

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn the_popover_lists_every_job_and_the_footer_counts_the_others() {
    let mut app = synthetic(3);
    let export = exporting(&mut app, 240);
    export.advance(42, Some("_DSC8341.JPG".into()));
    let _deleting = start_job(
        &mut app,
        "Deleting 12 photos",
        JobProgress::Indeterminate,
        false,
    );

    assert!(app.shows_text("+1"));
    assert!(!app.shows("batch-progress-cancel"));
    app.click("batch-progress");
    assert!(app.shows_text("Deleting 12 photos"));
    assert!(app.shows_text("Exporting to Finals"));
    assert!(app.shows_text("42 of 240"));
    assert!(app.shows_text("…"));
    assert!(app.shows_text("_DSC8341.JPG"));
    assert_eq!(app.state().batch_jobs.active().len(), 2);
}

#[test]
fn a_hairline_separates_the_jobs_in_the_popover() {
    let mut app = synthetic(3);
    let _export = exporting(&mut app, 10);
    let _deleting = start_job(
        &mut app,
        "Deleting 2 photos",
        JobProgress::Indeterminate,
        false,
    );
    let first = first_job_number(&app);
    app.click("batch-progress");

    let first_job = rect_of(&app, &format!("batch-job-{first}"));
    let second_job = rect_of(&app, &format!("batch-job-{}", first + 1));
    let divider = rect_of(&app, "batch-job-divider");
    assert!(first_job[1] + first_job[3] <= divider[1]);
    assert!(divider[1] + divider[3] <= second_job[1]);
}

#[test]
fn a_single_job_has_no_hairline() {
    let mut app = synthetic(3);
    let _export = exporting(&mut app, 10);
    app.click("batch-progress");

    assert!(!app.shows("batch-job-divider"));
}

#[test]
fn only_cancellable_jobs_offer_cancel_in_the_popover() {
    let mut app = synthetic(3);
    let _export = exporting(&mut app, 10);
    let _deleting = start_job(
        &mut app,
        "Deleting 2 photos",
        JobProgress::Indeterminate,
        false,
    );
    let export_number = first_job_number(&app);

    app.click("batch-progress");

    assert!(app.shows(&format!("batch-job-{export_number}-cancel")));
    assert!(!app.shows(&format!("batch-job-{}-cancel", export_number + 1)));
}

#[test]
fn cancelling_from_the_popover_signals_the_worker_and_shows_cancelling() {
    let mut app = synthetic(3);
    let job = exporting(&mut app, 10);
    let number = first_job_number(&app);
    app.click("batch-progress");

    app.click(&format!("batch-job-{number}-cancel"));

    assert!(job.is_cancelled());
    assert!(app.shows_text("Cancelling…"));
    assert!(!app.shows(&format!("batch-job-{number}-cancel")));
    assert!(app.state().batch_jobs.primary().unwrap().cancelling);
}

#[test]
fn the_footer_cancel_button_cancels_without_opening_the_popover() {
    let mut app = synthetic(3);
    let job = exporting(&mut app, 10);

    app.click("batch-progress-cancel");

    assert!(job.is_cancelled());
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(!app.shows("batch-progress-cancel"));
    assert!(app.shows_text("Cancelling…"));
    assert!(app.shows("batch-progress"));
}

#[test]
fn the_footer_slot_and_the_open_popover_go_when_the_last_job_finishes() {
    let mut app = synthetic(3);
    let first = exporting(&mut app, 10);
    let second = start_job(
        &mut app,
        "Deleting 2 photos",
        JobProgress::Indeterminate,
        false,
    );
    app.click("batch-progress");

    first.finish();
    app.settle();
    assert!(app.shows("batch-jobs-popover"));
    assert!(!app.shows_text("+1"));
    second.finish();
    app.settle();

    assert!(!app.shows("batch-progress"));
    assert!(!app.shows("batch-jobs-popover"));
    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn the_popover_stacked_beneath_another_dialog_goes_when_the_last_job_finishes() {
    let mut app = synthetic(3);
    let job = exporting(&mut app, 10);
    app.click("batch-progress");
    app.runtime
        .update(|state, _| state.overlay.open_over(Overlay::Shortcuts));
    app.settle();

    job.finish();
    app.settle();
    assert!(matches!(app.state().overlay.top, Overlay::Shortcuts));
    app.runtime.update(|state, _| {
        state.close_the_top_dialog();
        state.check_invariants();
    });

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn the_progress_slot_cannot_be_toggled_open_when_no_job_runs() {
    let mut app = synthetic(3);

    app.runtime.update(|state, _| {
        state.toggle_batch_jobs_popover();
        state.check_invariants();
    });

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn a_long_label_gives_way_instead_of_pushing_the_photo_counts_off_the_footer() {
    let config = tempfile::tempdir().unwrap();
    let options = Options {
        synthetic_count: 3,
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, config, (700.0, 600.0));
    let _job = start_job(
        &mut app,
        "Exporting to a folder with a remarkably long name that keeps going and going",
        determinate(10),
        true,
    );

    let slot = rect_of(&app, "batch-progress-slot");
    let counts = rect_of(&app, "counts");
    assert!(!overlaps(slot, counts), "{slot:?} {counts:?}");
    assert!(counts[0] + counts[2] <= 700.0);
}

#[test]
fn a_notice_beside_the_open_popover_covers_neither_it_nor_the_footer_slot() {
    let mut app = synthetic(3);
    let _job = exporting(&mut app, 10);
    app.click("batch-progress");

    app.runtime.update(|state, transaction| {
        state.notices.show_notice("Deleted 2 photos".into());
        transaction.instant();
    });
    app.settle();

    let notice = rect_of(&app, "toast");
    for key in ["batch-jobs-popover", "batch-progress"] {
        assert!(!overlaps(notice, rect_of(&app, key)), "{key}: {notice:?}");
    }
    assert!(notice[0] + notice[2] <= SIZE.0 && notice[1] + notice[3] <= SIZE.1);
}

#[test]
fn closing_while_a_job_runs_asks_first_and_the_question_goes_when_it_finishes() {
    let mut app = synthetic(3);
    assert_eq!(close_response(&mut app), CloseResponse::Close);
    let job = exporting(&mut app, 10);

    assert_eq!(close_response(&mut app), CloseResponse::Defer);
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));
    assert!(app.shows_text("Operations are running"));
    job.finish();
    app.settle();

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(close_response(&mut app), CloseResponse::Close);
}

#[test]
fn keeping_the_app_running_leaves_the_job_alone() {
    let mut app = synthetic(3);
    let job = exporting(&mut app, 10);
    close_response(&mut app);

    app.click("keep-running");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(!job.is_cancelled());
    assert!(!app.state().batch_jobs.is_idle());
}

#[test]
fn the_question_names_both_ingest_and_operations_when_both_run() {
    let mut app = synthetic(3);
    app.runtime.update(|state, _| {
        state
            .ingest
            .runs
            .push(CardRun::starting(CardId(1), "NIKON D5", Media::Xqd));
    });
    let _job = exporting(&mut app, 10);

    close_response(&mut app);

    assert!(app.shows_text("Ingest and operations are running"));
}

fn photos_to_export(count: usize) -> (TempDir, Vec<ExportEntry>) {
    let folder = tempfile::tempdir().unwrap();
    let entries = (0..count)
        .map(|position| {
            let source = folder.path().join(format!("p{position}.jpg"));
            std::fs::write(
                &source,
                jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
            )
            .unwrap();
            ExportEntry {
                source,
                record: crate::state::tests::record_named("p"),
                orientation: photorig_core::Orientation::Normal,
                crop: None,
                is_scanned: true,
                rename: None,
                codes: std::sync::Arc::new(photorig_meta::CodeReplacementSet::empty(None)),
                resize: None,
                convert_to_srgb: false,
            }
        })
        .collect();
    (folder, entries)
}

fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

#[test]
fn an_export_reports_what_it_copied_and_clears_its_job() {
    let mut app = synthetic(3);
    let (source_folder, entries) = photos_to_export(2);
    let target = tempfile::tempdir().unwrap();
    let job = exporting(&mut app, entries.len());
    let sink = app.state().uploads.sink();
    let request = ExportRequest {
        folder: target.path().join("Finals"),
        entries,
        check: SaveCheck::not_needed(),
    };

    run_export(request, sink, job);
    app.settle();

    assert_eq!(toast_message(&app).as_deref(), Some("Exported 2 photos"));
    assert!(app.state().batch_jobs.is_idle());
    assert!(target.path().join("Finals/p0.jpg").exists());
    drop(source_folder);
}

#[test]
fn an_export_that_panics_reports_what_it_finished_and_the_next_export_runs() {
    let mut app = synthetic(3);
    let (_source_folder, entries) = photos_to_export(3);
    let target = tempfile::tempdir().unwrap();
    let job = exporting(&mut app, entries.len());
    let sink = app.state().uploads.sink();
    let request = ExportRequest {
        folder: target.path().join("Finals"),
        entries,
        check: SaveCheck::not_needed(),
    };

    run_export_writing_with(
        |entry, _| {
            assert!(!entry.source.ends_with("p1.jpg"), "exporting fails");
            Ok(())
        },
        request,
        sink,
        job,
    );
    app.settle();

    let detail = app.state().notices.toast().unwrap().detail.clone();
    assert_eq!(toast_message(&app).as_deref(), Some("Export failed"));
    assert_eq!(
        detail.as_deref(),
        Some("the work stopped unexpectedly after 1 photo")
    );
    assert!(app.state().batch_jobs.is_idle());
    let (_source_folder, entries) = photos_to_export(1);
    let job = exporting(&mut app, entries.len());
    let sink = app.state().uploads.sink();
    let request = ExportRequest {
        folder: target.path().join("Again"),
        entries,
        check: SaveCheck::not_needed(),
    };
    run_export(request, sink, job);
    assert!(target.path().join("Again/p0.jpg").exists());
}

#[test]
fn a_cancelled_export_stops_reports_it_and_clears_its_job() {
    let mut app = synthetic(3);
    let (source_folder, entries) = photos_to_export(3);
    let target = tempfile::tempdir().unwrap();
    let job = exporting(&mut app, entries.len());
    app.runtime.update(|state, _| {
        let id = state.batch_jobs.primary().unwrap().id;
        state.cancel_batch_job(id);
    });
    let sink = app.state().uploads.sink();
    let request = ExportRequest {
        folder: target.path().join("Finals"),
        entries,
        check: SaveCheck::not_needed(),
    };

    run_export(request, sink, job);
    app.settle();

    assert_eq!(toast_message(&app).as_deref(), Some("Export cancelled"));
    assert!(app.state().batch_jobs.is_idle());
    assert!(!target.path().join("Finals").exists());
    drop(source_folder);
}

#[test]
fn exporting_from_the_dialog_starts_a_job_that_ends_with_the_export() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ]);
    let mut app = open(&folder);
    let target = tempfile::tempdir().unwrap();
    app.command_key('a');

    app.key_with(Key::Command('e'), shift_command());
    app.click("export-browse");
    app.runtime
        .resolve_file_dialog(Some(target.path().join("Finals")))
        .unwrap();
    app.settle();
    app.click("export-run");

    app.wait_until("the export finishes", |state| {
        state
            .notices
            .toast()
            .as_ref()
            .is_some_and(|toast| toast.message == "Exported 2 photos")
    });
    app.wait_until("the job ends", |state| state.batch_jobs.is_idle());
    assert!(target.path().join("Finals/a.jpg").exists());
    assert!(target.path().join("Finals/b.jpg").exists());
}
