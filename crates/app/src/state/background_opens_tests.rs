use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use photorig_core::MetadataFields;
use photorig_meta::{PhotoMetadata, write_photo_metadata};
use rune::Tx;

use super::State;
use super::changed_while_away::ChangedPhoto;
use super::reading_without_blocking_tests::state_over;
use super::refresh::inspect;
use crate::metadata::UnsavedChanges;
use crate::shooting_info::tests::jpeg_with_exposure;

const PHOTO_COUNT: usize = 12;

fn folder_of_captioned_jpegs() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..PHOTO_COUNT {
        let jpeg = folder.path().join(format!("p{number:02}.jpg"));
        std::fs::write(&jpeg, jpeg_with_exposure(1)).unwrap();
        write_caption(&jpeg, &format!("Frame {number}"));
    }
    folder
}

fn write_caption(jpeg: &Path, caption: &str) {
    let captioned = PhotoMetadata {
        fields: MetadataFields {
            description: Some(caption.into()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(jpeg, &captioned).unwrap();
}

fn every_photo() -> Vec<usize> {
    (0..PHOTO_COUNT).collect()
}

fn is_open(state: &State, index: usize) -> bool {
    state.metadata.is_open(state.photos.records()[index].id)
}

fn opened_count(state: &State) -> usize {
    (0..PHOTO_COUNT)
        .filter(|&index| is_open(state, index))
        .count()
}

fn wait_until_every_photo_is_open(state: &mut State) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while Instant::now() < give_up {
        state.apply_metadata_events(&mut Tx::default());
        if opened_count(state) == PHOTO_COUNT {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the photos never opened");
}

#[test]
fn selecting_many_photos_returns_before_their_metadata_is_read() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_over(folder.path(), false);
    state.metadata.hold_background_opens();

    state.select_several(every_photo());

    assert!(opened_count(&state) < PHOTO_COUNT);
    state.metadata.release_background_opens();
    wait_until_every_photo_is_open(&mut state);
    let caption = |index: usize| {
        let photo = state.photos.records()[index].id;
        state.metadata.fields(photo).unwrap().description.clone()
    };
    assert_eq!(caption(7).as_deref(), Some("Frame 7"));
}

#[test]
fn selecting_a_few_photos_opens_them_before_the_call_returns() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_over(folder.path(), false);
    state.metadata.hold_background_opens();

    state.select_several(vec![1, 2, 3]);

    assert!((1..=3).all(|index| is_open(&state, index)));
}

#[test]
fn changing_the_selection_stops_reading_the_old_one() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_over(folder.path(), false);
    state.metadata.hold_background_opens();
    state.select_several(every_photo());

    state.select_several(vec![0, 1]);
    state.metadata.release_background_opens();
    std::thread::sleep(Duration::from_millis(200));
    state.apply_metadata_events(&mut Tx::default());

    assert!(!is_open(&state, 9));
}

#[test]
fn opening_the_inspector_reads_the_selection_without_blocking() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_over(folder.path(), false);
    state.toggle_metadata_panel(&mut Tx::default());
    state.select_several(every_photo());
    assert!(!is_open(&state, 9));
    state.metadata.hold_background_opens();

    state.toggle_metadata_panel(&mut Tx::default());

    assert!(!is_open(&state, 9));
    state.metadata.release_background_opens();
    wait_until_every_photo_is_open(&mut state);
}

#[test]
fn closing_the_inspector_stops_reading_the_selection() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_over(folder.path(), false);
    state.metadata.hold_background_opens();
    state.select_several(every_photo());

    state.toggle_metadata_panel(&mut Tx::default());
    state.metadata.release_background_opens();
    std::thread::sleep(Duration::from_millis(200));
    state.apply_metadata_events(&mut Tx::default());

    assert!(!is_open(&state, 9));
}

#[test]
fn a_selected_photo_changed_from_outside_is_opened_again() {
    let folder = folder_of_captioned_jpegs();
    let mut state = state_over(folder.path(), false);
    state.select_several(every_photo());
    wait_until_every_photo_is_open(&mut state);
    write_caption(&folder.path().join("p07.jpg"), "Rewritten");
    let changed = ChangedPhoto {
        index: 7,
        marks_shown_when_checked: state.photos.marks_shown_of(7).unwrap(),
        rescanned: inspect(
            state.loader.items()[7].clone(),
            None,
            SystemTime::UNIX_EPOCH,
            &UnsavedChanges::default(),
        ),
    };

    state.show_changed_photos(vec![changed], &mut Tx::default());

    wait_until_every_photo_is_open(&mut state);
    let photo = state.photos.records()[7].id;
    let caption = state.metadata.fields(photo).unwrap().description.as_deref();
    assert_eq!(caption, Some("Rewritten"));
}
