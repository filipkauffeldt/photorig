use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use photorig_core::{Action, MetadataFields, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::Tx;

use super::marking::{AutoAdvance, Mark};
use super::reading_without_blocking_tests::state_over;
use super::{JobProgress, State};
use crate::shooting_info::tests::jpeg_with_exposure;

const PHOTO_COUNT: usize = 12;

fn folder_of_captioned_jpegs() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..PHOTO_COUNT {
        let jpeg = jpeg_number(folder.path(), number);
        std::fs::write(&jpeg, jpeg_with_exposure(1)).unwrap();
        let captioned = PhotoMetadata {
            fields: MetadataFields {
                description: Some(format!("Frame {number}")),
                ..MetadataFields::default()
            },
            ..PhotoMetadata::default()
        };
        write_photo_metadata(&jpeg, &captioned).unwrap();
    }
    folder
}

fn jpeg_number(folder: &Path, number: usize) -> PathBuf {
    folder.join(format!("p{number:02}.jpg"))
}

fn state_with_every_photo_selected(folder: &Path) -> State {
    let mut state = state_over(folder, false);
    state.metadata.hold_background_opens();
    state.select_several((0..PHOTO_COUNT).collect());
    state
}

fn rate_the_selection(state: &mut State, rating: u8) {
    state.mark(
        Mark::Rate(Rating(rating)),
        AutoAdvance::Suppressed,
        &mut Tx::default(),
    );
}

fn rating_of(state: &State, index: usize) -> Rating {
    state.photos.records()[index].rating
}

fn every_photo_is_rated(state: &State, rating: u8) -> bool {
    (0..PHOTO_COUNT).all(|index| rating_of(state, index) == Rating(rating))
}

fn finish_the_batch(state: &mut State) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while Instant::now() < give_up {
        state.apply_metadata_events(&mut Tx::default());
        state.apply_batch_job_events();
        if state.batch_jobs.is_idle() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the batch never finished");
}

fn let_late_reads_land(state: &mut State) {
    std::thread::sleep(Duration::from_millis(200));
    state.apply_metadata_events(&mut Tx::default());
    state.apply_batch_job_events();
}

#[test]
fn rating_many_unread_photos_waits_behind_a_job_and_rates_them_once_read() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());

    rate_the_selection(&mut state, 4);

    let job = state.batch_jobs.primary().expect("a job is shown");
    assert_eq!(job.label, "Marking photos");
    assert!(job.cancellable);
    assert_eq!(
        job.progress,
        JobProgress::Determinate {
            done: 0,
            total: PHOTO_COUNT
        }
    );
    assert!(!every_photo_is_rated(&state, 4));
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);
    assert!(every_photo_is_rated(&state, 4));
    state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&jpeg_number(folder.path(), 5)).unwrap();
    assert_eq!(saved.rating, Rating(4));
    assert_eq!(saved.fields.description.as_deref(), Some("Frame 5"));
}

#[test]
fn undoing_a_rating_that_waited_for_reads_takes_back_every_photo_in_one_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    rate_the_selection(&mut state, 4);
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    state.apply(Action::Undo, &mut Tx::default());

    assert!(every_photo_is_rated(&state, 0));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn cancelling_the_job_leaves_the_photos_and_the_undo_history_alone() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    rate_the_selection(&mut state, 4);
    let job = state.batch_jobs.primary().unwrap().id;

    state.cancel_batch_job(job);
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(every_photo_is_rated(&state, 0));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn switching_folders_drops_the_waiting_rating_instead_of_applying_it_there() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    rate_the_selection(&mut state, 4);

    state.forget_metadata_of_the_open_folder();
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(every_photo_is_rated(&state, 0));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn a_second_batch_is_refused_while_the_first_waits_for_its_reads() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    rate_the_selection(&mut state, 4);

    rate_the_selection(&mut state, 2);
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    assert!(every_photo_is_rated(&state, 4));
}

#[test]
fn rating_photos_already_in_memory_needs_no_job() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    state.metadata.release_background_opens();
    finish_the_selection_reads(&mut state);
    state.metadata.hold_background_opens();

    rate_the_selection(&mut state, 3);

    assert!(state.batch_jobs.is_idle());
    assert!(every_photo_is_rated(&state, 3));
}

fn finish_the_selection_reads(state: &mut State) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while Instant::now() < give_up {
        state.apply_metadata_events(&mut Tx::default());
        let all_open =
            (0..PHOTO_COUNT).all(|index| state.metadata.is_open(state.photos.records()[index].id));
        if all_open {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the selection never opened");
}
