use std::path::Path;
use std::time::{Duration, Instant};

use photorig_core::Action;
use photorig_meta::{
    Crop, CropStatement, MetadataChange, PhotoMetadata, read_photo_metadata, write_metadata_change,
};
use rune::Tx;

use super::State;
use super::reading_without_blocking_tests::state_over;
use crate::crop_picture::tests::{dng_with_preview, dng_with_the_wide_crop_cut_into_its_preview};
use crate::facts::tests::jpeg_taken_with;

const CROPPABLE: usize = 12;
// The listing order of the files made below, after the croppable ones.
const PORTRAIT: usize = CROPPABLE;
const CROPPED_PREVIEW_DNG: usize = CROPPABLE + 1;
const VIDEO: usize = CROPPABLE + 2;
const WHOLE_PREVIEW_DNG: usize = CROPPABLE + 3;

const CROP: Crop = Crop {
    left: 0.1,
    top: 0.2,
    right: 0.7,
    bottom: 0.8,
    angle_degrees: 0.0,
};

// The first photo is cropped, the others of its shape are not.
fn folder_to_paste_in() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let write = |name: &str, orientation: u16| {
        let jpeg = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", orientation);
        std::fs::write(folder.path().join(name), jpeg).unwrap();
    };
    for number in 0..CROPPABLE {
        write(&format!("a{number:02}.jpg"), 1);
    }
    write("b.jpg", 6);
    write("d.mov", 1);
    let rename = |from: &str, to: &str| {
        std::fs::rename(folder.path().join(from), folder.path().join(to)).unwrap();
    };
    dng_with_the_wide_crop_cut_into_its_preview(folder.path());
    rename("a.DNG", "c.dng");
    rename("a.xmp", "c.xmp");
    dng_with_preview(folder.path(), (600, 400));
    rename("a.DNG", "e.dng");
    let uncropped = PhotoMetadata::default();
    let cropped = PhotoMetadata {
        crop: CropStatement::Cropped(CROP),
        ..PhotoMetadata::default()
    };
    let change = MetadataChange::between(&uncropped, &cropped);
    write_metadata_change(&folder.path().join("a00.jpg"), &change).unwrap();
    folder
}

fn state_with_the_first_crop_copied(folder: &Path) -> State {
    let mut state = state_over(folder, false);
    state.apply(Action::CopyCrop, &mut Tx::default());
    state
}

fn paste_on(state: &mut State, targets: impl IntoIterator<Item = usize>) {
    state.select_several(targets.into_iter().collect());
    state.apply(Action::PasteCrop, &mut Tx::default());
}

fn finish_the_paste(state: &mut State) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while Instant::now() < give_up {
        state.apply_metadata_events(&mut Tx::default());
        state.apply_batch_job_events();
        if state.batch_jobs.is_idle() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the paste never finished");
}

fn wait_for_a_message(state: &mut State) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while message(state).is_empty() {
        assert!(Instant::now() < give_up, "nothing was said");
        state.apply_metadata_events(&mut Tx::default());
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn message(state: &State) -> &str {
    state
        .notices
        .toast()
        .map_or("", |toast| toast.message.as_str())
}

fn cropped(state: &State) -> Vec<usize> {
    (0..state.photos.image_count())
        .filter(|&index| state.photos.crop_of(index) == Some(CROP))
        .collect()
}

#[test]
fn a_paste_to_many_photos_is_one_undo_step_and_says_what_it_skipped() {
    let folder = folder_to_paste_in();
    let mut state = state_with_the_first_crop_copied(folder.path());

    paste_on(&mut state, 0..=WHOLE_PREVIEW_DNG);
    finish_the_paste(&mut state);

    assert_eq!(
        message(&state),
        "Pasted crop to 13 photos. Skipped 3: video, preview already cropped, different shape"
    );
    let every_croppable: Vec<usize> = (0..CROPPABLE).chain([WHOLE_PREVIEW_DNG]).collect();
    assert_eq!(cropped(&state), every_croppable);
    state.apply(Action::Undo, &mut Tx::default());
    assert_eq!(cropped(&state), [0]);
    state.apply(Action::Redo, &mut Tx::default());
    assert_eq!(cropped(&state), every_croppable);
    state.metadata.wait_for_saves();
    let written = read_photo_metadata(&folder.path().join("e.dng")).unwrap();
    assert_eq!(written.crop, CropStatement::Cropped(CROP));
    state.select(WHOLE_PREVIEW_DNG);
    state.apply(Action::CopyCrop, &mut Tx::default());
    wait_for_a_message(&mut state);
    assert_eq!(message(&state), "Copied crop");
}

#[test]
fn a_paste_which_skips_every_photo_records_no_undo_step() {
    let folder = folder_to_paste_in();
    let mut state = state_with_the_first_crop_copied(folder.path());

    paste_on(&mut state, [PORTRAIT, CROPPED_PREVIEW_DNG, VIDEO]);
    finish_the_paste(&mut state);

    assert_eq!(
        message(&state),
        "No crop pasted. Skipped 3: video, preview already cropped, different shape"
    );
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn copying_from_a_photo_without_a_crop_says_so_and_keeps_the_earlier_copy() {
    let folder = folder_to_paste_in();
    let mut state = state_over(folder.path(), false);
    paste_on(&mut state, [1]);
    assert_eq!(message(&state), "No crop copied");
    state.select(0);
    state.apply(Action::CopyCrop, &mut Tx::default());

    state.select(2);
    state.apply(Action::CopyCrop, &mut Tx::default());

    assert_eq!(message(&state), "No crop to copy");
    paste_on(&mut state, [1]);
    finish_the_paste(&mut state);
    assert_eq!(cropped(&state), [0, 1]);
}

#[test]
fn reading_the_folder_again_drops_a_paste_still_reading_sizes() {
    let folder = folder_to_paste_in();
    let mut state = state_with_the_first_crop_copied(folder.path());
    state.cropping.clipboard.gate().hold();
    paste_on(&mut state, 0..CROPPABLE);
    assert!(state.cropping.clipboard.is_pasting());

    state.read_metadata_from_files();
    state.cropping.clipboard.gate().release();
    finish_the_paste(&mut state);

    assert_eq!(message(&state), "Stopped: the folder was read again");
    assert!(state.metadata.next_to_undo().is_none());
}

#[test]
fn undo_cancels_a_paste_still_reading_sizes_and_a_second_paste_waits() {
    let folder = folder_to_paste_in();
    let mut state = state_with_the_first_crop_copied(folder.path());
    state.cropping.clipboard.gate().hold();
    paste_on(&mut state, 0..CROPPABLE);
    state.apply(Action::PasteCrop, &mut Tx::default());
    assert_eq!(
        message(&state),
        "Wait for the photos in progress to finish opening"
    );

    state.apply(Action::Undo, &mut Tx::default());
    state.cropping.clipboard.gate().release();
    finish_the_paste(&mut state);

    assert_eq!(message(&state), "Cancelled");
    assert_eq!(cropped(&state), [0]);
}

#[test]
fn pasting_while_crops_are_hidden_says_so_and_offers_to_show_them() {
    let folder = folder_to_paste_in();
    let mut state = state_with_the_first_crop_copied(folder.path());
    state.settings.general.show_crop = false;

    paste_on(&mut state, [1, 2]);
    finish_the_paste(&mut state);

    assert_eq!(message(&state), "Pasted crop to 2 photos. Crop hidden");
    assert!(state.notices.toast().unwrap().shows_hidden_crop);
}

#[test]
fn a_crop_tool_opened_while_sizes_are_read_is_closed_by_the_paste() {
    let folder = folder_to_paste_in();
    let mut state = state_with_the_first_crop_copied(folder.path());
    state.cropping.clipboard.gate().hold();
    paste_on(&mut state, [1, 2]);
    state.select(1);
    state.apply(Action::Crop, &mut Tx::default());
    let give_up = Instant::now() + Duration::from_secs(30);
    while state.cropping.tool().is_none() {
        assert!(Instant::now() < give_up, "the crop tool never opened");
        state.apply_metadata_events(&mut Tx::default());
        std::thread::sleep(Duration::from_millis(2));
    }

    state.cropping.clipboard.gate().release();
    finish_the_paste(&mut state);

    assert!(state.cropping.tool().is_none());
    assert_eq!(cropped(&state), [0, 1, 2]);
}
