use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use photorig_core::{Action, MetadataFields, Orientation, Rating};
use photorig_meta::{
    FieldMode, MetadataTemplate, PhotoMetadata, read_photo_metadata, write_photo_metadata,
};
use rune::{Mods, Tx};

use super::marking::{AutoAdvance, Mark};
use super::reading_without_blocking_tests::state_over;
use super::{JobProgress, Overlay, State};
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
        Mark::Rate(Rating::new(rating).unwrap()),
        AutoAdvance::Suppressed,
        &mut Tx::default(),
    );
}

fn rating_of(state: &State, index: usize) -> Rating {
    state.photos.records()[index].rating
}

fn every_photo_is_rated(state: &State, rating: u8) -> bool {
    (0..PHOTO_COUNT).all(|index| rating_of(state, index) == Rating::new(rating).unwrap())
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
    assert_eq!(saved.rating, Rating::new(4).unwrap());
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

fn refresh_and_wait(state: &mut State) {
    state.refresh_folder();
    let give_up = Instant::now() + Duration::from_secs(30);
    while state.refresh.is_refreshing_folder() {
        assert!(Instant::now() < give_up, "the refresh never finished");
        state.apply_refresh_messages(&mut Tx::default());
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_folder_refresh_while_a_rating_waits_for_reads_does_not_strand_it() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    rate_the_selection(&mut state, 4);

    refresh_and_wait(&mut state);
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    assert!(every_photo_is_rated(&state, 4));
}

#[test]
fn photos_leaving_while_a_rating_waits_for_reads_do_not_strand_it() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    rate_the_selection(&mut state, 4);

    state.withdraw_photos_at(&[0], &mut Tx::default());
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    assert!((1..PHOTO_COUNT).all(|index| rating_of(&state, index) == Rating::new(4).unwrap()));
    assert_eq!(rating_of(&state, 0), Rating::default());
}

#[test]
fn a_template_whose_photos_all_left_the_folder_ends_without_a_word() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    apply_the_template_to_the_selection(&mut state);
    let every_photo: Vec<usize> = (0..PHOTO_COUNT).collect();

    state.withdraw_photos_at(&every_photo, &mut Tx::default());
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    assert!(state.notices.toast().is_none());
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

fn turn_the_selection_right(state: &mut State) {
    state.apply(Action::RotateRight, &mut Tx::default());
}

fn nothing_is_turned(state: &State) -> bool {
    (0..PHOTO_COUNT).all(|index| state.photos.orientation_of(index) == Orientation::default())
}

#[test]
fn rotating_many_unread_photos_waits_behind_a_job_and_turns_them_once_read() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());

    turn_the_selection_right(&mut state);

    let job = state.batch_jobs.primary().expect("a job is shown");
    assert_eq!(job.label, "Rotating photos");
    assert!(nothing_is_turned(&state));
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);
    let turned = |index| state.photos.orientation_of(index);
    assert!(
        (0..PHOTO_COUNT)
            .all(|index| turned(index) == turned(0) && turned(index) != Orientation::default())
    );
    state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&jpeg_number(folder.path(), 3)).unwrap();
    assert_eq!(saved.orientation, Some(turned(3)));
    assert_eq!(saved.fields.description.as_deref(), Some("Frame 3"));
}

#[test]
fn undoing_a_rotation_that_waited_for_reads_turns_every_photo_back_in_one_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    turn_the_selection_right(&mut state);
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    state.apply(Action::Undo, &mut Tx::default());

    assert!(nothing_is_turned(&state));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn cancelling_a_rotation_turns_no_photo() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    turn_the_selection_right(&mut state);
    let job = state.batch_jobs.primary().unwrap().id;

    state.cancel_batch_job(job);
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(nothing_is_turned(&state));
}

#[test]
fn switching_folders_drops_the_waiting_rotation() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    turn_the_selection_right(&mut state);

    state.forget_metadata_of_the_open_folder();
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(nothing_is_turned(&state));
}

fn kiel_template() -> MetadataTemplate {
    let kiel = MetadataFields {
        city: Some("Kiel".into()),
        ..MetadataFields::default()
    };
    MetadataTemplate::from_fields(&kiel, FieldMode::Replace)
}

fn apply_the_template_to_the_selection(state: &mut State) {
    state.apply_to_the_selection(&kiel_template(), &mut Tx::default());
}

fn city_of(state: &State, index: usize) -> Option<String> {
    let photo = state.photos.records()[index].id;
    state.metadata.fields(photo)?.city.clone()
}

fn no_photo_has_a_city(state: &State) -> bool {
    (0..PHOTO_COUNT).all(|index| city_of(state, index).is_none())
}

#[test]
fn applying_a_template_to_many_unread_photos_waits_behind_a_job_and_fills_them_once_read() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());

    apply_the_template_to_the_selection(&mut state);

    let job = state.batch_jobs.primary().expect("a job is shown");
    assert_eq!(job.label, "Applying template");
    assert!(job.cancellable);
    assert!(no_photo_has_a_city(&state));
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);
    assert!((0..PHOTO_COUNT).all(|index| city_of(&state, index).as_deref() == Some("Kiel")));
    state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&jpeg_number(folder.path(), 8)).unwrap();
    assert_eq!(saved.fields.city.as_deref(), Some("Kiel"));
    assert_eq!(saved.fields.description.as_deref(), Some("Frame 8"));
}

#[test]
fn undoing_a_template_that_waited_for_reads_empties_every_photo_in_one_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    apply_the_template_to_the_selection(&mut state);
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    state.apply(Action::Undo, &mut Tx::default());

    assert!(no_photo_has_a_city(&state));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn cancelling_a_template_fills_no_photo_and_records_no_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    apply_the_template_to_the_selection(&mut state);
    let job = state.batch_jobs.primary().unwrap().id;

    state.cancel_batch_job(job);
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(no_photo_has_a_city(&state));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn switching_folders_drops_the_waiting_template() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_every_photo_selected(folder.path());
    apply_the_template_to_the_selection(&mut state);

    state.forget_metadata_of_the_open_folder();
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(no_photo_has_a_city(&state));
}

fn state_with_frame_zeros_metadata_copied_and_every_photo_selected(folder: &Path) -> State {
    let mut state = state_over(folder, false);
    state.click(0, Mods::default());
    state.apply(Action::CopyMetadataDefault, &mut Tx::default());
    state.metadata.hold_background_opens();
    state.select_several((0..PHOTO_COUNT).collect());
    state
}

fn caption_of(state: &State, index: usize) -> Option<String> {
    let photo = state.photos.records()[index].id;
    state.metadata.fields(photo)?.description.clone()
}

fn every_photo_still_has_its_own_caption(state: &State) -> bool {
    (0..PHOTO_COUNT).all(|index| caption_of(state, index) == Some(format!("Frame {index}")))
}

#[test]
fn pasting_onto_many_unread_photos_waits_behind_a_job_and_pastes_once_read() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_frame_zeros_metadata_copied_and_every_photo_selected(folder.path());

    state.apply(Action::PasteMetadata, &mut Tx::default());

    let job = state.batch_jobs.primary().expect("a job is shown");
    assert_eq!(job.label, "Pasting metadata");
    assert!(job.cancellable);
    assert_ne!(caption_of(&state, 5).as_deref(), Some("Frame 0"));
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);
    assert!((0..PHOTO_COUNT).all(|index| caption_of(&state, index).as_deref() == Some("Frame 0")));
    state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&jpeg_number(folder.path(), 6)).unwrap();
    assert_eq!(saved.fields.description.as_deref(), Some("Frame 0"));
}

#[test]
fn undoing_a_paste_that_waited_for_reads_restores_every_caption_in_one_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_frame_zeros_metadata_copied_and_every_photo_selected(folder.path());
    state.apply(Action::PasteMetadata, &mut Tx::default());
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    state.apply(Action::Undo, &mut Tx::default());

    assert!(every_photo_still_has_its_own_caption(&state));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn cancelling_a_paste_changes_no_caption_and_records_no_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_frame_zeros_metadata_copied_and_every_photo_selected(folder.path());
    state.apply(Action::PasteMetadata, &mut Tx::default());
    let job = state.batch_jobs.primary().unwrap().id;

    state.cancel_batch_job(job);
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn switching_folders_drops_the_waiting_paste() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_frame_zeros_metadata_copied_and_every_photo_selected(folder.path());
    state.apply(Action::PasteMetadata, &mut Tx::default());

    state.forget_metadata_of_the_open_folder();
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(state.metadata.next_to_undo().is_none());
}

fn state_with_a_find_that_matches_every_caption(folder: &Path) -> State {
    let mut state = state_over(folder, false);
    state.toggle_metadata_panel(&mut Tx::default());
    state.select_several((0..PHOTO_COUNT).collect());
    state.apply(Action::FindReplace, &mut Tx::default());
    if let Some(find) = state.find_text_mut() {
        find.text = "Frame".to_owned();
    }
    if let Some(replacement) = state.replacement_text_mut() {
        replacement.text = "Shot".to_owned();
    }
    state.find_inputs_changed(&mut Tx::default());
    wait_until_the_find_has_read_every_photo(&mut state);
    state.metadata.hold_background_opens();
    state
}

fn wait_until_the_find_has_read_every_photo(state: &mut State) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while Instant::now() < give_up {
        state.apply_metadata_events(&mut Tx::default());
        if !state.find_is_reading() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the find never finished reading");
}

fn replace_every_match(state: &mut State) {
    state.replace_every_match(&mut Tx::default());
}

fn every_photo_says(state: &State, prefix: &str) -> bool {
    (0..PHOTO_COUNT)
        .all(|index| caption_of(state, index).is_some_and(|caption| caption.starts_with(prefix)))
}

#[test]
fn replacing_in_many_unread_photos_waits_behind_a_job_and_replaces_once_read() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_a_find_that_matches_every_caption(folder.path());

    replace_every_match(&mut state);

    let job = state.batch_jobs.primary().expect("a job is shown");
    assert_eq!(job.label, "Replacing text");
    assert!(job.cancellable);
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);
    assert!(every_photo_says(&state, "Shot "));
    state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&jpeg_number(folder.path(), 4)).unwrap();
    assert_eq!(saved.fields.description.as_deref(), Some("Shot 4"));
}

#[test]
fn undoing_a_replacement_that_waited_for_reads_restores_every_caption_in_one_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_a_find_that_matches_every_caption(folder.path());
    replace_every_match(&mut state);
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    state.apply(Action::Undo, &mut Tx::default());

    assert!(every_photo_says(&state, "Frame "));
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn cancelling_a_replacement_changes_no_caption_and_records_no_step() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_a_find_that_matches_every_caption(folder.path());
    replace_every_match(&mut state);
    let job = state.batch_jobs.primary().unwrap().id;

    state.cancel_batch_job(job);
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(state.metadata.next_to_undo().is_none());
    assert!(!every_photo_says(&state, "Shot "));
}

#[test]
fn switching_folders_drops_the_waiting_replacement() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_a_find_that_matches_every_caption(folder.path());
    replace_every_match(&mut state);

    state.forget_metadata_of_the_open_folder();
    state.metadata.release_background_opens();
    let_late_reads_land(&mut state);

    assert!(state.batch_jobs.is_idle());
    assert!(state.metadata.next_to_undo().is_none());
    assert!(!every_photo_says(&state, "Shot "));
}

fn state_with_an_unsaved_rating(folder: &Path) -> State {
    let mut state = state_over(folder, false);
    state.metadata.hold_background_opens();
    state.open_fields_of(0);
    std::fs::write(jpeg_number(folder, 0), b"no jpeg any more").unwrap();
    state.select_several(vec![0]);
    rate_the_selection(&mut state, 3);
    state.metadata.wait_for_saves();
    assert!(!state.metadata.unsaved().is_empty());
    state
}

#[test]
fn nothing_is_asked_about_discarding_while_a_batch_waits_for_opens() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_an_unsaved_rating(folder.path());
    state.select_several((0..PHOTO_COUNT).collect());
    rate_the_selection(&mut state, 4);

    state.ask_to_discard_unsaved_metadata();

    assert!(matches!(state.overlay.top, Overlay::None));
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);
}

#[test]
fn a_batch_started_while_the_discarded_photos_are_read_reaches_every_photo() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_with_an_unsaved_rating(folder.path());
    std::fs::write(jpeg_number(folder.path(), 0), jpeg_with_exposure(1)).unwrap();
    state.away_check.hold_the_worker();
    state.ask_to_discard_unsaved_metadata();
    state.discard_unsaved_metadata();
    state.select_several((0..PHOTO_COUNT).collect());

    rate_the_selection(&mut state, 4);
    state.away_check.release_the_worker();
    let give_up = Instant::now() + Duration::from_secs(30);
    while state.holds.photos_are_held() {
        assert!(Instant::now() < give_up, "the photos were never read");
        state.apply_changes_found_while_away(&mut Tx::default());
        std::thread::sleep(Duration::from_millis(2));
    }
    state.metadata.release_background_opens();
    finish_the_batch(&mut state);

    assert!(every_photo_is_rated(&state, 4));
    state.metadata.wait_for_saves();
    let discarded = read_photo_metadata(&jpeg_number(folder.path(), 0)).unwrap();
    assert_eq!(discarded.rating, Rating::new(4).unwrap());
}
