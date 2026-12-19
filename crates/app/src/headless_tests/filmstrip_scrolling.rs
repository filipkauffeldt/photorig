use rune::{Key, WheelEvent};

use super::grid_scrollbar::advance;
use super::*;
use crate::state::FILMSTRIP;

const PHOTO_COUNT: u32 = 500;
const MOST_FRAMES_MOUNTED_AT_ONCE: usize = 100;
const A_SCREENFUL_AND_MORE: usize = 40;

fn single_view_of_a_long_folder() -> Harness {
    let mut app = synthetic(PHOTO_COUNT);
    app.type_text("e");
    app.wait_for_the_strip_pictures();
    app
}

fn mounted_frames(app: &Harness) -> usize {
    app.strip_frames().len()
}

fn current_frame_key(app: &Harness) -> String {
    format!("s{}", app.state().browsing.cursor())
}

fn current_frame_is_inside_the_strip(app: &Harness) -> bool {
    let [strip_left, _, strip_width, _] = rect_of(app, FILMSTRIP);
    let [left, _, width, _] = rect_of(app, &current_frame_key(app));
    left >= strip_left && left + width <= strip_left + strip_width
}

fn strip_offset(app: &Harness) -> f64 {
    app.runtime
        .scroll_offset_f64(FILMSTRIP)
        .expect("the strip is a scroll viewport")
        .0
}

fn swipe_sideways_over_the_strip(app: &mut Harness, delta_x: f32) {
    let (x, y) = app.position(FILMSTRIP);
    app.runtime
        .wheel_event(WheelEvent::new(delta_x, 0.0).at(x, y).notch(true));
    advance(app, 0.5);
}

#[test]
fn a_long_folder_mounts_only_a_window_of_frames_in_the_strip() {
    let app = single_view_of_a_long_folder();

    assert!(mounted_frames(&app) > 0);
    assert!(
        mounted_frames(&app) < MOST_FRAMES_MOUNTED_AT_ONCE,
        "{} of {PHOTO_COUNT} frames mounted",
        mounted_frames(&app)
    );
    assert!(!app.shows("s499"));
}

#[test]
fn a_sideways_swipe_over_the_strip_scrolls_it_and_leaves_the_cursor_alone() {
    let mut app = single_view_of_a_long_folder();
    let before = strip_offset(&app);

    swipe_sideways_over_the_strip(&mut app, -300.0);

    assert_eq!(app.state().browsing.cursor(), 0);
    assert!(
        strip_offset(&app) > before + 20.0,
        "the strip did not move: {before} -> {}",
        strip_offset(&app)
    );
}

#[test]
fn the_wheel_scrolling_down_over_the_strip_still_steps_to_the_next_photo() {
    let mut app = single_view_of_a_long_folder();
    let (x, y) = app.position(FILMSTRIP);

    app.runtime
        .wheel_event(WheelEvent::new(0.0, -120.0).at(x, y).notch(true));
    advance(&mut app, 0.5);

    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn stepping_through_the_photos_keeps_the_current_frame_inside_the_strip() {
    let mut app = single_view_of_a_long_folder();

    for _ in 0..A_SCREENFUL_AND_MORE {
        app.press(Key::Right);
    }
    advance(&mut app, 1.0);

    assert_eq!(app.state().browsing.cursor(), A_SCREENFUL_AND_MORE);
    assert!(current_frame_is_inside_the_strip(&app));
    assert!(mounted_frames(&app) < MOST_FRAMES_MOUNTED_AT_ONCE);
}

#[test]
fn jumping_to_the_last_photo_brings_its_frame_into_the_strip() {
    let mut app = single_view_of_a_long_folder();

    app.press(Key::End);
    advance(&mut app, 1.0);

    assert_eq!(app.state().browsing.cursor(), PHOTO_COUNT as usize - 1);
    assert!(current_frame_is_inside_the_strip(&app));
    assert!(!app.shows("s0"));
}

#[test]
fn jumping_back_to_the_first_photo_brings_its_frame_back() {
    let mut app = single_view_of_a_long_folder();
    app.press(Key::End);
    advance(&mut app, 1.0);

    app.press(Key::Home);
    advance(&mut app, 1.0);

    assert!(current_frame_is_inside_the_strip(&app));
    assert!(app.shows("s0"));
}

#[test]
fn opening_the_single_view_from_the_middle_of_the_grid_shows_that_frame() {
    let mut app = synthetic(PHOTO_COUNT);
    app.runtime.update(|state, transaction| {
        state.move_cursor(250, transaction);
        transaction.instant();
    });
    app.type_text("e");
    advance(&mut app, 1.0);

    assert!(current_frame_is_inside_the_strip(&app));
}

#[test]
fn thumbnails_far_from_the_frames_in_view_are_let_go() {
    let mut app = single_view_of_a_long_folder();
    assert!(app.state().thumbnails.peek(0).is_some());

    app.press(Key::End);
    app.wait_for_the_strip_pictures();

    assert!(app.state().thumbnails.peek(0).is_none());
}

#[test]
fn scrolling_the_strip_sideways_by_hand_does_not_snap_back_to_the_cursor() {
    let mut app = single_view_of_a_long_folder();
    swipe_sideways_over_the_strip(&mut app, -300.0);
    let after_the_swipe = strip_offset(&app);

    advance(&mut app, 1.0);

    assert_eq!(strip_offset(&app), after_the_swipe);
}
