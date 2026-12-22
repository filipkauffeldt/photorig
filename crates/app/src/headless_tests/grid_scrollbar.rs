use super::*;
use crate::theme::size;

pub(super) fn advance(app: &mut Harness, seconds: f32) {
    let frames = (seconds * 60.0).round() as usize;
    for _ in 0..frames {
        app.runtime.frame(1.0 / 60.0);
    }
}

fn grid_scroll_bar_element(app: &Harness, key: &str) -> rune::ElementInfo {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| {
            element.key.as_deref() == Some(key) && element.path.contains("grid-scroll-area")
        })
        .unwrap_or_else(|| panic!("no grid scroll bar element {key:?}"))
}

fn grid_scroll_bar_opacity(app: &Harness) -> f32 {
    grid_scroll_bar_element(app, "scroll-bar").opacity
}

fn grid_rect(app: &Harness) -> [f32; 4] {
    rect_of(app, "grid")
}

fn at_the_right_edge_of_the_grid(app: &Harness) -> (f32, f32) {
    let [left, top, width, height] = grid_rect(app);
    (left + width - 4.0, top + height / 2.0)
}

fn wait_for_the_thumbnails_to_settle(app: &mut Harness) {
    app.wait_until("the thumbnails of the grid", |state| {
        state.loader.thumbnails_outstanding() == 0
    });
    app.settle();
}

pub(super) fn wheel_grid(app: &mut Harness, delta_y: f32) {
    let [left, top, width, height] = grid_rect(app);
    let (x, y) = (left + width / 2.0, top + height / 2.0);
    app.runtime
        .wheel_event(rune::WheelEvent::new(0.0, delta_y).at(x, y).notch(true));
    app.settle();
}

#[test]
fn the_scrollbar_stays_hidden_when_the_grid_fits_the_viewport() {
    let mut app = synthetic(4);
    advance(&mut app, 0.3);

    assert_eq!(grid_scroll_bar_element(&app, "scroll-bar").rect[3], 0.0);
    assert_eq!(grid_scroll_bar_element(&app, "thumb").rect[3], 0.0);
    assert_eq!(app.state().browsing.grid().scroll_offset(), 0.0);
}

#[test]
fn the_scrollbar_is_hidden_at_rest_on_a_long_grid() {
    let mut app = synthetic(500);
    advance(&mut app, 0.5);

    assert_eq!(grid_scroll_bar_opacity(&app), 0.0);
}

#[test]
fn the_scrollbar_appears_on_scroll_and_fades_out_after_the_hold() {
    let mut app = synthetic(500);
    wait_for_the_thumbnails_to_settle(&mut app);
    wheel_grid(&mut app, -400.0);
    advance(&mut app, 0.3);

    assert!(
        app.state().browsing.grid().scroll_offset() > 0.0,
        "the wheel scrolls the grid"
    );
    assert!(
        grid_scroll_bar_opacity(&app) > 0.99,
        "scrolling reveals the scrollbar: {}",
        grid_scroll_bar_opacity(&app)
    );

    let [_, first_top, _, _] = grid_scroll_bar_element(&app, "thumb").rect;
    wheel_grid(&mut app, -400.0);
    advance(&mut app, 0.3);
    let [_, second_top, _, _] = grid_scroll_bar_element(&app, "thumb").rect;
    assert!(
        second_top > first_top + 5.0,
        "the thumb follows scroll progress: {first_top} -> {second_top}"
    );

    advance(&mut app, 0.3);
    assert!(
        grid_scroll_bar_opacity(&app) > 0.99,
        "the scrollbar holds while the hold lasts"
    );
    advance(&mut app, 1.1);
    assert_eq!(
        grid_scroll_bar_opacity(&app),
        0.0,
        "the scrollbar fades out after the hold"
    );
}

#[test]
fn hovering_the_middle_of_the_grid_leaves_the_scrollbar_hidden() {
    let mut app = synthetic(500);
    let (_, middle_y) = app.position("c2");
    app.runtime.pointer_move(SIZE.0 / 2.0, middle_y);
    advance(&mut app, 0.5);

    assert_eq!(grid_scroll_bar_opacity(&app), 0.0);
}

#[test]
fn leaving_the_right_edge_hides_the_scrollbar() {
    let mut app = synthetic(500);
    let (right_edge_x, right_edge_y) = at_the_right_edge_of_the_grid(&app);
    app.runtime.pointer_move(right_edge_x, right_edge_y);
    advance(&mut app, 0.5);
    assert!(
        grid_scroll_bar_opacity(&app) > 0.99,
        "hovering the right edge reveals the scrollbar: {}",
        grid_scroll_bar_opacity(&app)
    );

    let (_, middle_y) = app.position("c2");
    app.runtime.pointer_move(SIZE.0 / 2.0, middle_y);
    advance(&mut app, 0.5);

    assert_eq!(grid_scroll_bar_opacity(&app), 0.0);
}

#[test]
fn hovering_the_right_edge_reveals_the_scrollbar_and_dragging_the_thumb_jumps_down_the_grid() {
    let mut app = synthetic(500);
    let (right_edge_x, right_edge_y) = at_the_right_edge_of_the_grid(&app);
    app.runtime.pointer_move(right_edge_x, right_edge_y);
    advance(&mut app, 0.5);

    assert!(
        grid_scroll_bar_opacity(&app) > 0.99,
        "hovering the right edge reveals the scrollbar: {}",
        grid_scroll_bar_opacity(&app)
    );

    let [thumb_left, thumb_top, thumb_width, thumb_height] =
        grid_scroll_bar_element(&app, "thumb").rect;
    assert!(
        (thumb_width - size::SCROLLBAR_WIDTH).abs() < 0.01,
        "the thumb rests at its thin width: {thumb_width}"
    );
    let thumb_x = thumb_left + thumb_width / 2.0;
    let thumb_y = thumb_top + thumb_height / 2.0;
    app.runtime.pointer_move(thumb_x, thumb_y);
    advance(&mut app, 0.3);
    let [thumb_left, thumb_top, thumb_width, thumb_height] =
        grid_scroll_bar_element(&app, "thumb").rect;
    assert!(
        (thumb_width - size::SCROLLBAR_HOVER_WIDTH).abs() < 0.01,
        "hovering the thumb widens it: {thumb_width}"
    );
    let thumb_x = thumb_left + thumb_width / 2.0;
    let thumb_y = thumb_top + thumb_height / 2.0;
    let before = app.state().browsing.grid().scroll_offset();
    app.runtime.pointer_move(thumb_x, thumb_y);
    app.runtime.pointer_down(thumb_x, thumb_y);
    for step in 1..=8 {
        app.runtime
            .pointer_move(thumb_x, thumb_y + 15.0 * step as f32);
        app.runtime.frame(1.0 / 60.0);
    }
    app.runtime.pointer_up(thumb_x, thumb_y + 120.0);
    app.settle();
    let after = app.state().browsing.grid().scroll_offset();

    assert!(
        after > before + 100.0,
        "dragging the thumb scrolls the grid down: {before} -> {after}"
    );
}
