use rune::{GesturePhase, WheelEvent};

use super::grid_scrollbar::advance;
use super::*;
use crate::state::FILMSTRIP;
use crate::theme::size;

const PHOTO_COUNT: u32 = 500;
const PHOTOS_THAT_FIT_THE_STRIP: u32 = 4;

fn single_view_of(count: u32) -> Harness {
    let mut app = synthetic(count);
    app.type_text("e");
    app.wait_for_the_strip_pictures();
    app
}

fn strip_scroll_bar_element(app: &Harness, key: &str) -> rune::ElementInfo {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| {
            element.key.as_deref() == Some(key) && element.path.contains("filmstrip-scroll-area")
        })
        .unwrap_or_else(|| panic!("no filmstrip scroll bar element {key:?}"))
}

fn strip_scroll_bar_opacity(app: &Harness) -> f32 {
    strip_scroll_bar_element(app, "scroll-bar").opacity
}

fn at_the_bottom_edge_of_the_strip(app: &Harness) -> (f32, f32) {
    let [left, top, width, height] = rect_of(app, FILMSTRIP);
    (left + width / 2.0, top + height - 4.0)
}

fn over_the_middle_of_the_frames(app: &Harness) -> (f32, f32) {
    let [left, top, width, _] = rect_of(app, FILMSTRIP);
    (left + width / 2.0, top + 12.0)
}

fn swipe_sideways_over_the_strip(app: &mut Harness, delta_x: f32) {
    let (x, y) = app.position(FILMSTRIP);
    app.runtime
        .wheel_event(WheelEvent::new(delta_x, 0.0).at(x, y).notch(true));
    app.settle();
}

fn first_mounted_frame(app: &Harness) -> usize {
    app.strip_frames()[0].0
}

#[test]
fn the_scrollbar_stays_hidden_when_every_frame_fits_the_strip() {
    let mut app = single_view_of(PHOTOS_THAT_FIT_THE_STRIP);
    advance(&mut app, 0.3);

    assert_eq!(strip_scroll_bar_element(&app, "scroll-bar").rect[2], 0.0);
    assert_eq!(strip_scroll_bar_element(&app, "thumb").rect[2], 0.0);
}

#[test]
fn the_scrollbar_is_hidden_at_rest_on_a_long_strip() {
    let mut app = single_view_of(PHOTO_COUNT);
    advance(&mut app, 0.5);

    assert_eq!(strip_scroll_bar_opacity(&app), 0.0);
}

#[test]
fn the_scrollbar_appears_on_scroll_and_fades_out_after_the_hold() {
    let mut app = single_view_of(PHOTO_COUNT);
    swipe_sideways_over_the_strip(&mut app, -300.0);
    advance(&mut app, 0.3);

    assert!(
        strip_scroll_bar_opacity(&app) > 0.99,
        "scrolling reveals the scrollbar: {}",
        strip_scroll_bar_opacity(&app)
    );

    let [first_left, ..] = strip_scroll_bar_element(&app, "thumb").rect;
    swipe_sideways_over_the_strip(&mut app, -600.0);
    advance(&mut app, 0.3);
    let [second_left, ..] = strip_scroll_bar_element(&app, "thumb").rect;
    assert!(
        (second_left - first_left).abs() > 1.0,
        "the thumb follows the scroll: {first_left} -> {second_left}"
    );

    advance(&mut app, 0.3);
    assert!(
        strip_scroll_bar_opacity(&app) > 0.99,
        "the scrollbar holds while the hold lasts"
    );
    advance(&mut app, 1.1);
    assert_eq!(
        strip_scroll_bar_opacity(&app),
        0.0,
        "the scrollbar fades out after the hold"
    );
}

#[test]
fn hovering_the_frames_leaves_the_scrollbar_hidden() {
    let mut app = single_view_of(PHOTO_COUNT);
    let (x, y) = over_the_middle_of_the_frames(&app);
    app.runtime.pointer_move(x, y);
    advance(&mut app, 0.5);

    assert_eq!(strip_scroll_bar_opacity(&app), 0.0);
}

#[test]
fn leaving_the_bottom_edge_hides_the_scrollbar() {
    let mut app = single_view_of(PHOTO_COUNT);
    let (x, y) = at_the_bottom_edge_of_the_strip(&app);
    app.runtime.pointer_move(x, y);
    advance(&mut app, 0.5);
    assert!(
        strip_scroll_bar_opacity(&app) > 0.99,
        "hovering the bottom edge reveals the scrollbar: {}",
        strip_scroll_bar_opacity(&app)
    );

    let (x, y) = over_the_middle_of_the_frames(&app);
    app.runtime.pointer_move(x, y);
    advance(&mut app, 0.5);

    assert_eq!(strip_scroll_bar_opacity(&app), 0.0);
}

#[test]
fn hovering_the_bottom_edge_reveals_the_scrollbar_and_dragging_the_thumb_scrolls_the_strip() {
    let mut app = single_view_of(PHOTO_COUNT);
    let (x, y) = at_the_bottom_edge_of_the_strip(&app);
    app.runtime.pointer_move(x, y);
    advance(&mut app, 0.5);

    let [thumb_left, thumb_top, thumb_width, thumb_height] =
        strip_scroll_bar_element(&app, "thumb").rect;
    assert!(
        (thumb_height - size::SCROLLBAR_WIDTH).abs() < 0.01,
        "the thumb rests at its thin height: {thumb_height}"
    );
    let thumb_x = thumb_left + thumb_width / 2.0;
    let thumb_y = thumb_top + thumb_height / 2.0;
    app.runtime.pointer_move(thumb_x, thumb_y);
    advance(&mut app, 0.3);
    let [_, _, _, hovered_height] = strip_scroll_bar_element(&app, "thumb").rect;
    assert!(
        (hovered_height - size::SCROLLBAR_HOVER_WIDTH).abs() < 0.01,
        "hovering the thumb thickens it: {hovered_height}"
    );

    assert_eq!(first_mounted_frame(&app), 0);
    app.runtime.pointer_down(thumb_x, thumb_y);
    for step in 1..=8 {
        app.runtime
            .pointer_move(thumb_x + 15.0 * step as f32, thumb_y);
        app.runtime.frame(1.0 / 60.0);
    }
    app.runtime.pointer_up(thumb_x + 120.0, thumb_y);
    app.settle();

    assert!(
        first_mounted_frame(&app) > 5,
        "dragging the thumb right scrolls the strip along"
    );
}

#[test]
fn the_bottom_edge_zone_still_lets_a_click_reach_the_frame_below_it() {
    let mut app = single_view_of(PHOTO_COUNT);
    let [left, top, width, height] = rect_of(&app, "s3");
    let [strip_left, strip_top, strip_width, strip_height] = rect_of(&app, FILMSTRIP);
    assert!(left >= strip_left && left + width <= strip_left + strip_width);
    let marks_row = (
        left + width / 2.0,
        (top + height - 2.0).min(strip_top + strip_height - 1.0),
    );

    app.click_at(marks_row);

    assert_eq!(app.state().browsing.cursor(), 3);
}

#[test]
fn a_trackpad_swipe_sideways_reveals_the_scrollbar() {
    let mut app = single_view_of(PHOTO_COUNT);
    let (x, y) = app.position(FILMSTRIP);

    for step in 0..12 {
        let phase = match step {
            0 => GesturePhase::Began,
            _ => GesturePhase::Moved,
        };
        app.runtime.wheel_event(
            WheelEvent::new(-20.0, 0.0)
                .at(x, y)
                .precise(true)
                .phase(phase),
        );
        app.runtime.frame(1.0 / 60.0);
    }
    advance(&mut app, 0.3);

    assert!(
        strip_scroll_bar_opacity(&app) > 0.5,
        "{}",
        strip_scroll_bar_opacity(&app)
    );
}
