use std::path::Path;
use std::time::{Duration, Instant};

use photorig_core::{Action, Orientation, Rating};
use rune::WheelEvent;

use super::grid_scrollbar::wheel_grid;
use super::*;
use crate::facts::tests::dng_stating_only_its_orientation;

const LATEST_SECOND: usize = 59 * 60;

fn photos_taken_in_reverse_name_order(count: usize) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..count {
        write_photo_taken_at(folder.path(), number, LATEST_SECOND - number);
    }
    folder
}

fn write_photo_taken_at(folder: &Path, number: usize, second_of_the_hour: usize) {
    let taken = format!(
        "2026:12:01 10:{:02}:{:02}",
        second_of_the_hour / 60,
        second_of_the_hour % 60
    );
    std::fs::write(
        folder.join(photo_name(number)),
        jpeg_taken_with("NIKON Z 6", &taken, 1),
    )
    .unwrap();
}

fn photo_name(number: usize) -> String {
    format!("p{number:03}.jpg")
}

fn rate_on_disk(folder: &Path, number: usize, stars: u8) {
    let rated = photorig_meta::PhotoMetadata {
        rating: Rating::new(stars).unwrap(),
        ..photorig_meta::PhotoMetadata::default()
    };
    photorig_meta::write_photo_metadata(&folder.join(photo_name(number)), &rated).unwrap();
}

fn small_folder() -> TempDir {
    photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 09:00:00")])
}

#[derive(Debug, PartialEq)]
struct WhatTheUserSees {
    order: Vec<String>,
    cursor: String,
    scroll_offset: f32,
}

fn what_the_user_sees(app: &Harness) -> WhatTheUserSees {
    let state = app.state();
    WhatTheUserSees {
        order: app.visible_names(),
        cursor: state.photos.image_name(state.browsing.cursor()),
        scroll_offset: state.browsing.grid().scroll_offset().round(),
    }
}

impl Harness {
    fn switch_to(&mut self, folder: &TempDir) {
        self.runtime.update(|state, transaction| {
            state.open_folder(folder.path(), transaction);
        });
    }

    fn hold_the_capture_facts(&mut self) {
        self.runtime
            .update(|state, _| state.photos.scan_gate.hold());
    }

    fn release_the_capture_facts(&mut self) {
        self.runtime
            .update(|state, _| state.photos.scan_gate.release());
    }

    fn wait_until_settled(&mut self) {
        self.wait_for_the_capture_facts();
        self.wait_until("the restored view", |state| {
            !state.browsing.is_waiting_to_restore_a_view()
        });
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(150) {
            self.settle();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn first_frame_after_switching_to(&mut self, folder: &TempDir) -> WhatTheUserSees {
        self.hold_the_capture_facts();
        self.switch_to(folder);
        self.settle();
        let seen = what_the_user_sees(self);
        self.release_the_capture_facts();
        seen
    }

    fn scroll_the_grid_and_pick_a_photo_in_view(&mut self) {
        let (x, y) = self.position("grid");
        for _ in 0..2 {
            self.runtime
                .wheel_event(WheelEvent::new(0.0, -1200.0).at(x, y).notch(true));
            self.settle();
        }
        let [_, grid_top, _, grid_height] = rect_of(self, "grid");
        let inside =
            |rect: [f32; 4]| rect[1] > grid_top && rect[1] + rect[3] < grid_top + grid_height;
        let mut cells: Vec<usize> = (self.runtime.elements().into_iter())
            .filter(|element| inside(element.rect))
            .filter_map(|element| element.key?.strip_prefix('c')?.parse().ok())
            .collect();
        cells.sort_unstable();
        self.click(&format!("c{}", cells[cells.len() / 2]));
    }
}

#[test]
fn returning_to_a_folder_shows_its_settled_order_from_the_first_frame() {
    let folder = photos_taken_in_reverse_name_order(200);
    let other = small_folder();
    let mut app = open(&folder);
    app.scroll_the_grid_and_pick_a_photo_in_view();
    let settled = what_the_user_sees(&app);
    app.switch_to(&other);
    app.wait_until_settled();

    let first_frame = app.first_frame_after_switching_to(&folder);
    app.wait_until_settled();

    assert_eq!(first_frame, settled);
    assert_eq!(what_the_user_sees(&app), settled);
}

#[test]
fn returning_to_a_folder_sorted_by_rating_shows_its_settled_order_from_the_first_frame() {
    let folder = photos_taken_in_reverse_name_order(200);
    for number in (0..200).step_by(7) {
        rate_on_disk(folder.path(), number, (number % 5 + 1) as u8);
    }
    let other = small_folder();
    let mut app = open(&folder);
    app.choose_sort("sort-rating");
    app.wait_until("marks from disk", |state| {
        state
            .photos
            .records()
            .iter()
            .any(|record| record.rating.stars() > 0)
    });
    app.scroll_the_grid_and_pick_a_photo_in_view();
    app.type_text("4");
    let settled = what_the_user_sees(&app);
    app.switch_to(&other);
    app.wait_until_settled();

    let first_frame = app.first_frame_after_switching_to(&folder);
    app.wait_until_settled();

    assert_eq!(first_frame, settled);
    assert_eq!(what_the_user_sees(&app), settled);
}

#[test]
fn a_dng_rated_and_turned_here_is_shown_the_same_after_coming_back_to_its_folder() {
    let folder = tempfile::tempdir().unwrap();
    let dng = folder.path().join("a.DNG");
    std::fs::write(&dng, dng_stating_only_its_orientation(1)).unwrap();
    let mut taken = photorig_meta::PhotoMetadata::default();
    taken.fields.date_created = Some("2026-12-01T10:00:00".to_owned());
    photorig_meta::write_photo_metadata(&dng, &taken).unwrap();
    let other = small_folder();
    let mut app = open(&folder);
    app.wait_until_settled();
    let shown = |app: &Harness| {
        let record = &app.state().photos.records()[0];
        let turned = app.state().photos.orientation_of(0);
        (record.rating, record.orientation, turned)
    };
    app.type_text("3");
    app.runtime.update(|state, transaction| {
        state.apply(Action::RotateRight, transaction);
        state.metadata.wait_for_saves();
    });
    app.wait_until_settled();
    let before = shown(&app);
    let written = std::fs::read(&dng).unwrap();
    app.switch_to(&other);
    app.wait_until_settled();

    app.switch_to(&folder);
    app.wait_until("the written DNG to be read again", |state| {
        state.photos.records()[0].file_size == written.len() as u64
    });
    app.wait_until_settled();

    assert_eq!(before.0, Rating::new(3).unwrap());
    assert_eq!(before.2, Orientation::Rotate90);
    assert_eq!(shown(&app), before);
    assert_eq!(std::fs::read(&dng).unwrap(), written);
}

#[test]
fn a_photo_whose_file_changed_while_away_is_read_again_and_moves() {
    let folder = photos_taken_in_reverse_name_order(40);
    let other = small_folder();
    let mut app = open(&folder);
    assert_eq!(app.visible_names().first(), Some(&photo_name(39)));
    app.switch_to(&other);
    app.wait_until_settled();
    write_photo_taken_at(folder.path(), 20, 0);

    app.switch_to(&folder);

    app.wait_until("the changed photo to move first", |state| {
        state
            .browsing
            .order()
            .first()
            .map(|index| state.photos.image_name(index))
            == Some(photo_name(20))
    });
}

#[test]
fn a_photo_rated_on_disk_while_away_is_read_again_and_moves() {
    let folder = photos_taken_in_reverse_name_order(40);
    let other = small_folder();
    let mut app = open(&folder);
    app.choose_sort("sort-rating");
    app.switch_to(&other);
    app.wait_until_settled();
    rate_on_disk(folder.path(), 5, 3);

    app.switch_to(&folder);

    app.wait_until("the rated photo to move first", |state| {
        state
            .browsing
            .order()
            .first()
            .map(|index| state.photos.image_name(index))
            == Some(photo_name(5))
    });
}

#[test]
fn a_first_open_shows_the_remembered_place_only_once_the_order_is_final() {
    let folder = photos_taken_in_reverse_name_order(200);
    let other = small_folder();
    let mut app = open(&folder);
    app.scroll_the_grid_and_pick_a_photo_in_view();
    let settled = what_the_user_sees(&app);
    app.switch_to(&other);
    app.wait_until_settled();
    app.runtime.update(|state, _| state.save_before_closing());
    let mut app = restart(app);

    app.hold_the_capture_facts();
    app.switch_to(&folder);
    for _ in 0..20 {
        app.settle();
        assert_eq!(app.state().browsing.grid().scroll_offset(), 0.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    app.release_the_capture_facts();
    app.wait_until_settled();

    assert_eq!(what_the_user_sees(&app), settled);
}

impl Harness {
    fn let_the_grid_come_to_rest(&mut self) {
        for _ in 0..3 {
            self.runtime.frame(1.0);
        }
        self.settle();
    }

    fn wheel_the_grid_to_rest(&mut self, delta_y: f32) {
        wheel_grid(self, delta_y);
        self.let_the_grid_come_to_rest();
    }

    fn first_photo_in_view(&self) -> usize {
        let [_, grid_top, ..] = rect_of(self, "grid");
        (self.runtime.elements().into_iter())
            .filter(|element| element.rect[1] >= grid_top)
            .filter_map(|element| {
                let index: usize = element.key?.strip_prefix('c')?.parse().ok()?;
                Some((index, element.rect[1], element.rect[0]))
            })
            .min_by(|first, second| {
                (first.1, first.2)
                    .partial_cmp(&(second.1, second.2))
                    .unwrap()
            })
            .map(|(index, ..)| index)
            .expect("a photo in view")
    }

    fn assert_still_in_view(&mut self, photo: usize) {
        self.let_the_grid_come_to_rest();
        let [_, grid_top, _, grid_height] = rect_of(self, "grid");
        let [_, top, _, height] = rect_of(self, &format!("c{photo}"));
        assert!(
            top >= grid_top && top + height <= grid_top + grid_height,
            "photo {photo} is at {top}, out of the grid at {grid_top} to {}",
            grid_top + grid_height
        );
    }
}

fn assert_capture_times_leave_the_photos_in_view(folder: &TempDir, scrolled_by: f32) {
    let first = small_folder();
    let mut app = open(&first);
    app.hold_the_capture_facts();
    app.switch_to(folder);
    app.settle();
    app.wheel_the_grid_to_rest(scrolled_by);
    let cursor = app.state().browsing.cursor();
    let in_view = app.first_photo_in_view();

    app.release_the_capture_facts();
    app.wait_until_settled();

    app.assert_still_in_view(in_view);
    assert_eq!(app.state().browsing.cursor(), cursor);
}

#[test]
fn capture_times_arriving_leave_a_scrolled_grid_on_the_photos_in_view() {
    let reshuffled = photos_taken_in_reverse_name_order(200);

    assert_capture_times_leave_the_photos_in_view(&reshuffled, -1200.0);
}

#[test]
fn a_grid_scrolled_a_little_does_not_follow_the_first_photo_to_where_it_sorts() {
    let folder = tempfile::tempdir().unwrap();
    write_photo_taken_at(folder.path(), 0, LATEST_SECOND);
    for number in 1..200 {
        write_photo_taken_at(folder.path(), number, number);
    }

    // The first photo, under a cursor nobody chose, is still partly in view.
    assert_capture_times_leave_the_photos_in_view(&folder, -40.0);
}

#[test]
fn a_grid_scrolled_while_reading_is_not_moved_to_the_remembered_place() {
    let folder = photos_taken_in_reverse_name_order(200);
    let other = small_folder();
    let mut app = open(&folder);
    app.scroll_the_grid_and_pick_a_photo_in_view();
    let remembered = what_the_user_sees(&app).cursor;
    app.switch_to(&other);
    app.wait_until_settled();
    app.runtime.update(|state, _| state.save_before_closing());
    let mut app = restart(app);
    app.hold_the_capture_facts();
    app.switch_to(&folder);
    app.settle();
    app.wheel_the_grid_to_rest(-300.0);
    let in_view = app.first_photo_in_view();

    app.release_the_capture_facts();
    app.wait_until_settled();

    app.assert_still_in_view(in_view);
    assert_eq!(what_the_user_sees(&app).cursor, remembered);
}

#[test]
fn capture_times_arriving_during_a_wheel_glide_let_it_finish() {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..200 {
        write_photo_taken_at(folder.path(), number, number);
    }
    let first = small_folder();
    let mut app = open(&first);
    app.hold_the_capture_facts();
    app.switch_to(&folder);
    app.settle();
    app.wheel_the_grid_to_rest(-600.0);
    let one_wheel_turn = app.state().browsing.grid().scroll_offset();
    let [left, top, width, height] = rect_of(&app, "grid");
    let wheel = WheelEvent::new(0.0, -600.0).at(left + width / 2.0, top + height / 2.0);
    app.runtime.wheel_event(wheel.notch(true));
    app.run_three_frames();

    app.release_the_capture_facts();
    // Frames of no length take the batch in without moving the glide on.
    while app.state().photos.records()[199].capture_time.is_none() {
        std::thread::sleep(Duration::from_millis(2));
        app.runtime.frame(0.0);
    }
    assert!(app.state().browsing.grid().scroll_offset() < 2.0 * one_wheel_turn);
    app.let_the_grid_come_to_rest();

    assert_eq!(
        app.state().browsing.grid().scroll_offset(),
        2.0 * one_wheel_turn
    );
}

#[test]
fn a_reordered_row_above_the_photos_in_view_does_not_take_the_grid_with_it() {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..200 {
        // The row half out of view at the top trades places with the last one.
        let second = match number {
            15..20 => number + 180,
            195..200 => number - 180,
            _ => number,
        };
        write_photo_taken_at(folder.path(), number, second);
    }
    let first = small_folder();
    let mut app = open(&first);
    app.hold_the_capture_facts();
    app.switch_to(&folder);
    app.settle();
    app.wheel_the_grid_to_rest(-600.0);
    let seen = what_the_user_sees(&app);
    assert_eq!(app.first_photo_in_view(), 20);

    app.release_the_capture_facts();
    app.wait_until_settled();
    app.let_the_grid_come_to_rest();

    assert_eq!(app.first_photo_in_view(), 20);
    assert_eq!(what_the_user_sees(&app).scroll_offset, seen.scroll_offset);
}

impl Harness {
    fn thumbnails_held(&self) -> usize {
        self.state().thumbnails.usage().textures
    }

    fn cells_in_the_grid(&self) -> usize {
        (self.runtime.elements().into_iter())
            .filter_map(|element| element.key?.strip_prefix('c')?.parse::<usize>().ok())
            .count()
    }
}

#[test]
fn thumbnails_of_photos_moved_out_of_view_as_capture_times_arrive_are_let_go() {
    let first = small_folder();
    let reshuffled = photos_taken_in_reverse_name_order(240);
    let mut app = open(&first);
    app.hold_the_capture_facts();
    app.switch_to(&reshuffled);
    app.settle();
    let shown_in_name_order = app.cells_in_the_grid();

    app.release_the_capture_facts();
    app.wait_until_settled();

    assert!(shown_in_name_order > 0);
    assert!(app.thumbnails_held() <= app.cells_in_the_grid());
}

impl Harness {
    fn switch_to_and_read_only(&mut self, folder: &TempDir, photo_count: usize) {
        self.runtime
            .update(|state, _| state.photos.scan_gate.hold_after(photo_count));
        self.switch_to(folder);
        self.wait_until("the first photos", |state| {
            state.photos.image_count() > photo_count && dated_photos(state) == photo_count
        });
    }

    fn release_the_scan_and_wait(&mut self) {
        self.runtime
            .update(|state, _| state.photos.scan_gate.release());
        self.wait_until("every photo read", |state| {
            state.photos.has_read_every_photo()
        });
    }

    fn stars_of(&self, number: usize) -> u8 {
        let index = index_of_named_photo(self, &photo_name(number));
        self.state().photos.records()[index].rating.stars()
    }
}

fn dated_photos(state: &State) -> usize {
    (state.photos.records().iter())
        .filter(|record| record.capture_time.is_some())
        .count()
}

#[test]
fn returning_before_every_photo_was_read_shows_those_that_were_from_the_first_frame() {
    let folder = photos_taken_in_reverse_name_order(40);
    let other = small_folder();
    let mut app = open(&other);
    app.switch_to_and_read_only(&folder, 5);
    app.switch_to(&other);
    app.settle();

    app.switch_to(&folder);
    app.settle();

    assert_eq!(dated_photos(app.state()), 5);
    app.release_the_scan_and_wait();
    assert_eq!(dated_photos(app.state()), 40);
}

#[test]
fn a_photo_refreshed_before_the_scan_reached_it_is_known_after_returning() {
    let folder = photos_taken_in_reverse_name_order(3);
    let other = small_folder();
    let mut app = open(&other);
    app.hold_the_capture_facts();
    app.switch_to(&folder);
    app.settle();
    let saved_over = jpeg_taken_with("NIKON D750", "2026:12:02 11:00:00", 2);
    std::fs::write(folder.path().join(photo_name(1)), saved_over).unwrap();
    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| {
        !state.refresh.is_running() && state.photos.records()[1].capture_time.is_some()
    });
    app.switch_to(&other);
    app.settle();

    app.switch_to(&folder);
    app.settle();

    let refreshed = &app.state().photos.records()[1];
    assert_eq!(refreshed.camera.model.as_deref(), Some("NIKON D750"));
    app.release_the_scan_and_wait();
}

#[test]
fn marks_set_or_still_unread_when_leaving_are_all_shown_after_returning() {
    let folder = photos_taken_in_reverse_name_order(12);
    rate_on_disk(folder.path(), 5, 2);
    rate_on_disk(folder.path(), 7, 3);
    let other = small_folder();
    let mut app = open(&other);
    app.choose_sort("sort-rating");
    app.switch_to_and_read_only(&folder, 3);
    let rated = index_of_named_photo(&app, &photo_name(5));
    app.click(&format!("c{rated}"));
    app.type_text("4");

    app.switch_to(&other);
    app.settle();
    app.switch_to(&folder);
    app.settle();
    app.release_the_scan_and_wait();

    assert_eq!([app.stars_of(5), app.stars_of(7)], [4, 3]);
    assert_eq!(app.visible_names()[..2], [photo_name(5), photo_name(7)]);
    // As after any change of folder, the rating is no longer there to undo.
    app.command_key('z');
    assert_eq!(app.stars_of(5), 4);
}

#[test]
fn a_scan_left_behind_delivers_nothing_to_the_folder_shown_next() {
    let folder = photos_taken_in_reverse_name_order(12);
    rate_on_disk(folder.path(), 0, 5);
    let other = small_folder();
    let mut app = open(&other);
    app.hold_the_capture_facts();
    app.switch_to(&folder);
    app.settle();
    app.switch_to(&other);
    app.settle();

    app.release_the_scan_and_wait();
    app.wait_until_settled();

    assert_eq!(app.state().photos.records()[0].rating.stars(), 0);
}

#[test]
fn a_photo_changed_while_away_before_every_photo_was_read_is_read_again_and_moves() {
    let folder = photos_taken_in_reverse_name_order(40);
    let other = small_folder();
    let mut app = open(&other);
    app.switch_to_and_read_only(&folder, 5);
    app.switch_to(&other);
    app.settle();
    write_photo_taken_at(folder.path(), 2, 0);

    app.switch_to(&folder);
    app.settle();
    app.release_the_scan_and_wait();

    app.wait_until("the changed photo to move first", |state| {
        state
            .browsing
            .order()
            .first()
            .map(|index| state.photos.image_name(index))
            == Some(photo_name(2))
    });
}
