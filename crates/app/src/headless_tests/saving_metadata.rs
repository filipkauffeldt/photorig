use std::path::Path;
use std::sync::{Arc, Mutex};

use photorig_core::Rating;
use photorig_meta::{MetadataChange, PhotoMetadata, read_photo_metadata};
use rune::CloseResponse;

use super::*;
use crate::metadata::{
    EditedPhotos, MemoryStore, MetadataStore, ReadMetadata, SaveWave, SidecarStore,
};
use crate::state::Overlay;
use crate::work_gate::WorkGate;

const LABEL: &str = "Saving metadata";
const WITHIN_THE_DEBOUNCE: f64 = 0.2;
const BEYOND_THE_DEBOUNCE: f64 = 0.3;
const FRAME_SECONDS: f64 = 0.05;

type ScriptedWave = Arc<Mutex<Option<SaveWave>>>;

struct ScriptedStore {
    wave: ScriptedWave,
}

impl MetadataStore for ScriptedStore {
    fn load(&self, _: &Path) -> photorig_meta::Result<PhotoMetadata> {
        Ok(PhotoMetadata::default())
    }

    fn background_reader(&self) -> ReadMetadata {
        Box::new(|_| Ok(PhotoMetadata::default()))
    }

    fn save(&mut self, _: &Path, _: MetadataChange) {}

    fn save_wave(&mut self) -> Option<SaveWave> {
        *self.wave.lock().unwrap()
    }
}

fn app_with_scripted_saves() -> (Harness, ScriptedWave) {
    let mut app = synthetic(3);
    let wave = ScriptedWave::default();
    let store = ScriptedStore { wave: wave.clone() };
    app.runtime
        .update(move |state, _| state.metadata = EditedPhotos::new(store));
    app.settle();
    (app, wave)
}

fn saving(wave: &ScriptedWave, done: usize, total: usize) {
    *wave.lock().unwrap() = Some(SaveWave { done, total });
}

fn finished_saving(wave: &ScriptedWave) {
    *wave.lock().unwrap() = None;
}

fn pass(app: &mut Harness, seconds: f64) {
    for _ in 0..(seconds / FRAME_SECONDS).round() as usize {
        app.runtime.frame(FRAME_SECONDS);
    }
}

fn job_counts(app: &Harness) -> Option<(usize, usize)> {
    app.state().batch_jobs.primary()?.progress.counts()
}

fn close_response(app: &mut Harness) -> CloseResponse {
    let mut answer = CloseResponse::Close;
    app.runtime
        .update(|state, _| answer = state.ask_before_closing());
    app.settle();
    answer
}

fn slow_saves_of(app: &mut Harness, wave: &ScriptedWave, done: usize, total: usize) {
    saving(wave, done, total);
    pass(app, FRAME_SECONDS);
    pass(app, BEYOND_THE_DEBOUNCE);
}

#[test]
fn saves_that_finish_within_the_debounce_never_show_a_job() {
    let (mut app, wave) = app_with_scripted_saves();

    saving(&wave, 0, 1);
    pass(&mut app, WITHIN_THE_DEBOUNCE);
    assert!(app.state().batch_jobs.is_idle());
    finished_saving(&wave);
    pass(&mut app, WITHIN_THE_DEBOUNCE);

    assert!(app.state().batch_jobs.is_idle());
    assert!(!app.shows("batch-progress"));
}

#[test]
fn a_burst_of_quick_saves_never_adds_up_to_a_job() {
    let (mut app, wave) = app_with_scripted_saves();

    for _ in 0..5 {
        saving(&wave, 0, 1);
        pass(&mut app, WITHIN_THE_DEBOUNCE);
        assert!(app.state().batch_jobs.is_idle());
        finished_saving(&wave);
        pass(&mut app, FRAME_SECONDS);
    }

    assert!(app.state().batch_jobs.is_idle());
}

#[test]
fn saves_still_running_after_the_debounce_show_saving_metadata_with_their_counts() {
    let (mut app, wave) = app_with_scripted_saves();

    slow_saves_of(&mut app, &wave, 1, 4);

    let job = app.state().batch_jobs.primary().expect("the saves show");
    assert_eq!(job.label, LABEL);
    assert!(!job.cancellable);
    assert_eq!(job_counts(&app), Some((1, 4)));
    assert!(app.shows("batch-progress"));
    assert!(app.shows_text(LABEL));
    assert!(app.shows_text("1 / 4"));
    assert!(!app.shows("batch-progress-cancel"));
}

#[test]
fn the_job_appears_by_itself_when_the_user_sits_still() {
    let (mut app, wave) = app_with_scripted_saves();
    saving(&wave, 0, 2);
    app.runtime.frame(0.01);
    assert!(app.state().batch_jobs.is_idle());

    let deadline = app
        .runtime
        .wake_deadline()
        .expect("the app asks to be woken when the saves turn slow");
    let wait = deadline - app.runtime.clock();
    assert!(wait > 0.0 && wait <= 0.25, "{wait}");
    app.runtime.frame(wait);

    assert!(!app.state().batch_jobs.is_idle());
}

#[test]
fn the_job_follows_the_saves_as_they_finish_and_as_more_are_queued() {
    let (mut app, wave) = app_with_scripted_saves();
    slow_saves_of(&mut app, &wave, 1, 4);

    saving(&wave, 3, 4);
    pass(&mut app, FRAME_SECONDS);
    assert_eq!(job_counts(&app), Some((3, 4)));

    saving(&wave, 3, 9);
    pass(&mut app, FRAME_SECONDS);
    assert_eq!(job_counts(&app), Some((3, 9)));
    assert!(app.shows_text("3 / 9"));
}

#[test]
fn the_job_clears_the_moment_the_saves_finish() {
    let (mut app, wave) = app_with_scripted_saves();
    slow_saves_of(&mut app, &wave, 3, 4);

    finished_saving(&wave);
    pass(&mut app, FRAME_SECONDS);

    assert!(app.state().batch_jobs.is_idle());
    assert!(!app.shows("batch-progress"));
}

#[test]
fn a_new_wave_after_a_slow_one_waits_out_the_debounce_again() {
    let (mut app, wave) = app_with_scripted_saves();
    slow_saves_of(&mut app, &wave, 3, 4);
    finished_saving(&wave);
    pass(&mut app, FRAME_SECONDS);

    saving(&wave, 0, 1);
    pass(&mut app, WITHIN_THE_DEBOUNCE);

    assert!(app.state().batch_jobs.is_idle());
}

#[test]
fn quitting_asks_first_while_the_saves_show_and_stops_asking_when_they_finish() {
    let (mut app, wave) = app_with_scripted_saves();
    assert_eq!(close_response(&mut app), CloseResponse::Close);
    slow_saves_of(&mut app, &wave, 1, 4);

    assert_eq!(close_response(&mut app), CloseResponse::Defer);
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));
    finished_saving(&wave);
    pass(&mut app, FRAME_SECONDS);

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(close_response(&mut app), CloseResponse::Close);
}

#[test]
fn replacing_the_store_while_the_saves_show_clears_the_job() {
    let (mut app, wave) = app_with_scripted_saves();
    slow_saves_of(&mut app, &wave, 1, 4);

    app.runtime
        .update(|state, _| state.metadata = EditedPhotos::new(MemoryStore::default()));
    pass(&mut app, FRAME_SECONDS);

    assert!(app.state().batch_jobs.is_idle());
}

#[test]
fn a_real_rating_stuck_behind_a_slow_disk_shows_and_clears_when_the_write_lands() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01")]);
    let mut app = open(&folder);
    let gate = WorkGate::default();
    gate.hold();
    let slow_disk = gate.clone();
    app.runtime.update(move |state, _| {
        state.metadata = EditedPhotos::new(SidecarStore::with_write_gate(slow_disk));
    });

    app.type_text("3");
    assert!(app.state().batch_jobs.is_idle());
    pass(&mut app, WITHIN_THE_DEBOUNCE);
    pass(&mut app, BEYOND_THE_DEBOUNCE);

    assert_eq!(job_counts(&app), Some((0, 1)));
    assert!(app.shows_text(LABEL));
    gate.release();
    app.wait_until("the write lands", |state| state.batch_jobs.is_idle());
    app.runtime.state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&folder.path().join("a.jpg")).unwrap();
    assert_eq!(saved.rating, Rating::new(3).unwrap());
}
