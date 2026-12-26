use std::path::Path;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use photorig_preview::RgbaImage;

use super::*;
use crate::library;
use crate::shooting_info::tests::jpeg_with_exposure;

const FIRST_PHOTO: usize = 0;

fn photos_over(folder: &Path) -> Photos {
    let items = library::items_in_folder(folder).unwrap().items;
    Photos::listing(&items)
}

fn folder_of_exposure_jpegs(count: usize) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for index in 0..count {
        let path = folder.path().join(format!("{index}.jpg"));
        std::fs::write(path, jpeg_with_exposure(1)).unwrap();
    }
    folder
}

fn wide_grey_jpeg() -> Vec<u8> {
    let grey = RgbaImage {
        width: 64,
        height: 16,
        pixels: [90, 90, 90, 255].repeat(64 * 16),
    };
    photorig_preview::encode_jpeg(&grey, 80).unwrap()
}

fn wait_until(photos: &mut Photos, awaited: &str, done: impl Fn(&Photos) -> bool) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while Instant::now() < give_up {
        photos.take_shooting_info_reads();
        if done(photos) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for {awaited}");
}

fn let_the_reads_finish() {
    std::thread::sleep(Duration::from_millis(300));
}

fn first_frame() -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, 1)
        .and_then(|day| day.and_hms_opt(14, 0, 0))
        .unwrap()
}

#[test]
fn a_photo_asked_about_shows_what_its_record_knows_until_the_read_lands() {
    let folder = folder_of_exposure_jpegs(1);
    let mut photos = photos_over(folder.path());
    photos.records[FIRST_PHOTO].camera.model = Some("NIKON D750".into());
    let photo = photos.records[FIRST_PHOTO].id;

    photos.read_shooting_info_in_background_of(FIRST_PHOTO);

    let info = photos.shooting_info_of(photo).unwrap();
    assert_eq!(info.camera.as_deref(), Some("NIKON D750"));
    assert_eq!(info.size, None);
    assert!(!photos.has_read_shooting_info_of(photo));
}

#[test]
fn the_read_adds_the_size_and_the_exposure_to_the_photo_and_its_record() {
    let folder = folder_of_exposure_jpegs(1);
    let mut photos = photos_over(folder.path());
    let photo = photos.records[FIRST_PHOTO].id;
    photos.read_shooting_info_in_background_of(FIRST_PHOTO);

    wait_until(&mut photos, "the read", |photos| {
        photos.has_read_shooting_info_of(photo)
    });

    assert_eq!(photos.shooting_info_of(photo).unwrap().size, Some((48, 32)));
    assert_eq!(photos.records[FIRST_PHOTO].shooting.iso, Some(1600));
}

#[test]
fn a_quick_run_over_several_photos_still_reads_the_last_one() {
    let folder = folder_of_exposure_jpegs(5);
    let mut photos = photos_over(folder.path());
    let last = photos.records[4].id;

    for index in 0..5 {
        photos.read_shooting_info_in_background_of(index);
    }

    wait_until(&mut photos, "the last photo", |photos| {
        photos.has_read_shooting_info_of(last)
    });
    assert_eq!(photos.shooting_info_of(last).unwrap().size, Some((48, 32)));
}

#[test]
fn a_photo_whose_read_was_skipped_over_is_read_when_it_is_asked_about_again() {
    let folder = folder_of_exposure_jpegs(1);
    let mut photos = photos_over(folder.path());
    let photo = photos.records[FIRST_PHOTO].id;
    photos.shooting_info.insert(photo, ShootingInfo::default());
    photos.partly_known_shooting_info.insert(photo);

    photos.read_shooting_info_in_background_of(FIRST_PHOTO);

    wait_until(&mut photos, "the skipped photo", |photos| {
        photos.has_read_shooting_info_of(photo)
    });
    assert_eq!(photos.shooting_info_of(photo).unwrap().size, Some((48, 32)));
}

#[test]
fn a_read_from_the_previous_folder_does_not_land_on_the_new_folders_photo_with_the_same_id() {
    let previous = folder_of_exposure_jpegs(1);
    let next = tempfile::tempdir().unwrap();
    std::fs::write(next.path().join("0.jpg"), wide_grey_jpeg()).unwrap();
    let mut photos = photos_over(previous.path());
    photos.read_shooting_info_in_background_of(FIRST_PHOTO);
    let_the_reads_finish();

    let next_items = library::items_in_folder(next.path()).unwrap().items;
    photos.replace_with(&next_items, 0);
    photos.read_shooting_info_in_background_of(FIRST_PHOTO);
    let photo = photos.records[FIRST_PHOTO].id;

    wait_until(&mut photos, "the new folder's read", |photos| {
        photos.has_read_shooting_info_of(photo)
    });
    assert_eq!(photos.shooting_info_of(photo).unwrap().size, Some((64, 16)));
}

#[test]
fn a_photo_forgotten_while_its_read_ran_does_not_get_that_read() {
    let folder = folder_of_exposure_jpegs(1);
    let mut photos = photos_over(folder.path());
    let photo = photos.records[FIRST_PHOTO].id;
    photos.read_shooting_info_in_background_of(FIRST_PHOTO);
    let_the_reads_finish();

    photos.forget_what_was_read_of(FIRST_PHOTO);
    photos.take_shooting_info_reads();

    assert!(photos.shooting_info_of(photo).is_none());
}

#[test]
fn a_read_does_not_overwrite_what_changed_on_the_record_while_it_ran() {
    let folder = folder_of_exposure_jpegs(1);
    let mut photos = photos_over(folder.path());
    let photo = photos.records[FIRST_PHOTO].id;
    photos.read_shooting_info_in_background_of(FIRST_PHOTO);
    let_the_reads_finish();

    photos.show_capture_time_of(photo, first_frame());
    wait_until(&mut photos, "the read", |photos| {
        photos.has_read_shooting_info_of(photo)
    });

    assert_eq!(
        photos.records[FIRST_PHOTO].capture_time,
        Some(first_frame())
    );
}

#[test]
fn a_read_finds_its_record_even_when_the_record_is_not_at_its_ingest_position() {
    let folder = folder_of_exposure_jpegs(2);
    let mut photos = photos_over(folder.path());
    let photo = photos.records[1].id;
    photos.records.swap(0, 1);
    photos.read_shooting_info_in_background_of(FIRST_PHOTO);

    wait_until(&mut photos, "the read", |photos| {
        photos.has_read_shooting_info_of(photo)
    });

    assert_eq!(photos.records[FIRST_PHOTO].id, photo);
    assert_eq!(photos.records[FIRST_PHOTO].shooting.iso, Some(1600));
}

#[test]
fn reading_on_the_ui_thread_meanwhile_leaves_the_background_read_nothing_to_replace() {
    let folder = folder_of_exposure_jpegs(1);
    let mut photos = photos_over(folder.path());
    let photo = photos.records[FIRST_PHOTO].id;
    photos.read_shooting_info_in_background_of(FIRST_PHOTO);

    photos.read_shooting_info_of(FIRST_PHOTO);
    let_the_reads_finish();
    photos.take_shooting_info_reads();

    assert!(photos.has_read_shooting_info_of(photo));
    assert_eq!(photos.shooting_info_of(photo).unwrap().size, Some((48, 32)));
}
