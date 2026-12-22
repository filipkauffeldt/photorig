use std::path::Path;
use std::time::{Duration, Instant};

use photorig_core::Rating;
use rune::WheelEvent;

use super::*;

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
        self.runtime.update(|state, _| state.facts_gate.hold());
    }

    fn release_the_capture_facts(&mut self) {
        self.runtime.update(|state, _| state.facts_gate.release());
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
