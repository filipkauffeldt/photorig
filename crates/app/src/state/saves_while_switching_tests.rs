use std::path::Path;
use std::time::{Duration, Instant};

use photorig_core::{Action, Orientation, Rating};
use photorig_meta::read_photo_metadata;
use rune::{Mods, Tx};

use super::State;
use super::marking::{AutoAdvance, Mark};
use super::reading_without_blocking_tests::state_over;
use crate::facts::tests::dng_stating_only_its_orientation;
use crate::metadata::{EditedPhotos, SidecarStore};
use crate::shooting_info::tests::jpeg_with_exposure;
use crate::work_gate::WorkGate;

const LONGEST_SLOW_DISK: Duration = Duration::from_secs(5);
const SHORT_SLOW_DISK: Duration = Duration::from_millis(100);
const PATIENCE: Duration = Duration::from_secs(30);

fn folder_with_a_photo() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.jpg"), jpeg_with_exposure(1)).unwrap();
    folder
}

fn state_rating_the_photo_on_a_slow_disk(folder: &Path) -> (State, WorkGate) {
    let slow_disk = WorkGate::default();
    slow_disk.hold();
    let mut state = state_over(folder, false);
    state.metadata = EditedPhotos::new(SidecarStore::with_write_gate(slow_disk.clone()));
    state.click(0, Mods::default());
    state.mark(
        Mark::Rate(Rating::new(3).unwrap()),
        AutoAdvance::Suppressed,
        &mut Tx::default(),
    );
    (state, slow_disk)
}

fn release_the_disk_after(slow_disk: &WorkGate, delay: Duration) {
    let slow_disk = slow_disk.clone();
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        slow_disk.release();
    });
}

fn rating_on_disk(folder: &Path) -> Rating {
    read_photo_metadata(&folder.join("a.jpg")).unwrap().rating
}

fn wait_until(state: &mut State, awaited: &str, done: impl Fn(&State) -> bool) {
    let give_up = Instant::now() + PATIENCE;
    while Instant::now() < give_up {
        state.apply_metadata_events(&mut Tx::default());
        state.apply_refresh_messages(&mut Tx::default());
        if done(state) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for {awaited}");
}

#[test]
fn switching_folders_does_not_wait_for_the_saves_still_being_written() {
    let first = folder_with_a_photo();
    let second = folder_with_a_photo();
    let (mut state, slow_disk) = state_rating_the_photo_on_a_slow_disk(first.path());
    release_the_disk_after(&slow_disk, LONGEST_SLOW_DISK);

    state.view_only(second.path(), &mut Tx::default());

    assert_eq!(rating_on_disk(first.path()), Rating::default());
    slow_disk.release();
    state.metadata.wait_for_saves();
    assert_eq!(rating_on_disk(first.path()), Rating::new(3).unwrap());
}

#[test]
fn the_saves_made_before_a_switch_are_written_when_the_app_closes_after_it() {
    let first = folder_with_a_photo();
    let second = folder_with_a_photo();
    let (mut state, slow_disk) = state_rating_the_photo_on_a_slow_disk(first.path());
    state.view_only(second.path(), &mut Tx::default());
    release_the_disk_after(&slow_disk, SHORT_SLOW_DISK);

    state.save_before_closing();

    assert_eq!(rating_on_disk(first.path()), Rating::new(3).unwrap());
}

#[test]
fn refreshing_the_folder_does_not_wait_for_the_saves_but_reads_after_them() {
    let folder = folder_with_a_photo();
    let (mut state, slow_disk) = state_rating_the_photo_on_a_slow_disk(folder.path());
    release_the_disk_after(&slow_disk, LONGEST_SLOW_DISK);

    state.refresh_folder();

    assert!(state.refresh.is_running());
    assert_eq!(rating_on_disk(folder.path()), Rating::default());
    slow_disk.release();
    wait_until(&mut state, "the refresh", |state| {
        !state.refresh.is_running()
    });
    assert_eq!(rating_on_disk(folder.path()), Rating::new(3).unwrap());
}

#[test]
fn returning_to_a_folder_checks_changes_only_after_its_pending_saves_finish() {
    let first = folder_with_a_photo();
    let second = folder_with_a_photo();
    let (mut state, slow_disk) = state_rating_the_photo_on_a_slow_disk(first.path());
    release_the_disk_after(&slow_disk, LONGEST_SLOW_DISK);
    let give_up = Instant::now() + PATIENCE;
    while !state.photos.has_read_every_photo() {
        assert!(Instant::now() < give_up, "timed out reading the folder");
        state.apply_loader_events(&mut Tx::default());
        std::thread::sleep(Duration::from_millis(2));
    }
    state.remember_current_folder();

    state.view_only(second.path(), &mut Tx::default());
    state.finish_listing_folders(&mut Tx::default());
    state.view_only(first.path(), &mut Tx::default());
    state.finish_listing_folders(&mut Tx::default());
    std::thread::sleep(Duration::from_millis(50));
    assert!(!state.apply_changes_found_while_away(&mut Tx::default()));

    slow_disk.release();
    let give_up = Instant::now() + PATIENCE;
    while !state.apply_changes_found_while_away(&mut Tx::default()) {
        assert!(
            Instant::now() < give_up,
            "timed out waiting for the away check"
        );
        std::thread::sleep(Duration::from_millis(2));
    }

    assert_eq!(state.photos.records()[0].rating, Rating::new(3).unwrap());
    assert_eq!(rating_on_disk(first.path()), Rating::new(3).unwrap());
}

#[test]
fn a_turned_dng_is_not_shown_turned_twice_even_as_another_save_fails() {
    let folder = tempfile::tempdir().unwrap();
    for name in ["a.DNG", "b.DNG"] {
        std::fs::write(
            folder.path().join(name),
            dng_stating_only_its_orientation(1),
        )
        .unwrap();
    }
    let read_only = folder.path().join("b.DNG");
    let mut permissions = std::fs::metadata(&read_only).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&read_only, permissions).unwrap();
    let slow_disk = WorkGate::default();
    slow_disk.hold();
    let mut state = state_over(folder.path(), false);
    state.metadata = EditedPhotos::new(SidecarStore::with_write_gate(slow_disk.clone()));
    state.click(0, Mods::default());
    state.apply(Action::RotateRight, &mut Tx::default());
    state.click(1, Mods::default());
    state.mark(
        Mark::Rate(Rating::new(3).unwrap()),
        AutoAdvance::Suppressed,
        &mut Tx::default(),
    );

    slow_disk.release();
    state.metadata.wait_for_saves();
    state.apply_metadata_events(&mut Tx::default());

    assert!(state.unsaved_metadata_notice().is_some());
    assert_eq!(state.photos.records()[0].orientation, Orientation::Rotate90);
    assert_eq!(state.photos.orientation_of(0), Orientation::Rotate90);
    assert_eq!(state.photos.turns_of(0).clockwise_quarters(), 0);
}
