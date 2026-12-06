use std::path::Path;
use std::time::{Duration, Instant};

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
        cursor: state.image_name(state.cursor),
        scroll_offset: state.grid.scroll_offset.get().round(),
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
            !state.is_waiting_to_restore_a_view()
        });
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(150) {
            self.settle();
            std::thread::sleep(Duration::from_millis(5));
        }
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
        assert_eq!(app.state().grid.scroll_offset.get(), 0.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    app.release_the_capture_facts();
    app.wait_until_settled();

    assert_eq!(what_the_user_sees(&app), settled);
}
