use rune::{GesturePhase, Key, MagnifyEvent, WheelEvent};

use super::*;

fn cell_width(app: &Harness) -> f32 {
    app.state().grid_layout().cell_width
}

fn is_in_view(app: &Harness, key: &str) -> bool {
    let header_bottom = 58.0;
    let footer_top = SIZE.1 - 42.0;
    app.runtime
        .find(key)
        .is_some_and(|(_, y)| (header_bottom..footer_top).contains(&y))
}

fn rect_of(app: &Harness, key: &str) -> [f32; 4] {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap()
        .rect
}

#[test]
fn zoom_keys_step_between_six_and_two_per_row() {
    let mut app = synthetic(500);

    for _ in 0..10 {
        app.command_key('=');
    }
    assert_eq!(app.state().grid_layout().columns, 2);
    for _ in 0..10 {
        app.command_key('-');
    }

    assert_eq!(app.state().grid_layout().columns, 6);
    assert!(app.saved_settings().contains("thumbnails_per_row = 6.0"));
}

#[test]
fn the_focused_photo_stays_in_view_while_scaling() {
    let mut app = synthetic(500);
    app.press(Key::End);
    app.press(Key::Home);
    for _ in 0..40 {
        app.press(Key::Right);
    }

    for _ in 0..8 {
        app.command_key('=');
        assert!(is_in_view(&app, "c40"), "{}", cell_width(&app));
    }
    for _ in 0..8 {
        app.command_key('-');
        assert!(is_in_view(&app, "c40"), "{}", cell_width(&app));
    }
}

#[test]
fn command_wheel_scales_around_the_pointer() {
    let mut app = synthetic(500);
    app.runtime
        .wheel_xy(SIZE.0 / 2.0, SIZE.1 / 2.0, 0.0, -1_000.0);
    app.settle();
    let under_pointer = app.state().browsing.grid().visible_positions().start + 12;
    app.runtime.update(move |state, _| {
        state.browsing.stage_cursor(under_pointer);
    });
    app.settle();
    let cell = format!("c{under_pointer}");
    let (x, y) = app.position(&cell);
    let width_before = cell_width(&app);

    app.runtime
        .wheel_event(WheelEvent::new(0.0, 60.0).at(x, y).mods(command()));
    app.settle();

    assert!(cell_width(&app) > width_before);
    let [left, top, width, height] = rect_of(&app, &cell);
    assert!((top..=top + height).contains(&y), "{top} {height} {y}");
    assert!(left < x + width && left + width * 2.0 > x);
}

#[test]
fn pinching_scales_the_grid() {
    let mut app = synthetic(500);
    let (x, y) = app.position("c7");
    let width_before = cell_width(&app);

    app.runtime.magnify_event(MagnifyEvent::new(0.4).at(x, y));
    app.settle();

    assert!(cell_width(&app) > width_before);
}

#[test]
fn the_footer_slider_resizes_thumbnails() {
    let mut app = synthetic(500);
    let [left, top, width, height] = rect_of(&app, "thumbnail-size");

    app.click_at((left + width - 1.0, top + height / 2.0));

    assert_eq!(app.state().grid_layout().columns, 2);
}

#[test]
fn large_cells_load_larger_thumbnails() {
    let mut app = synthetic(50);
    assert_eq!(app.state().grid_thumbnail_edge(), 320);

    for _ in 0..8 {
        app.command_key('=');
    }

    assert_eq!(app.state().grid_thumbnail_edge(), 640);
    app.wait_until("larger thumbnails", |state| {
        state
            .thumbnails
            .peek(0)
            .is_some_and(|texture| texture.size().0 == 640)
    });
}

fn per_row(app: &Harness) -> f32 {
    app.state().settings.general.thumbnails_per_row.count()
}

fn end_the_wheel_run(app: &mut Harness) {
    app.runtime.wheel_ended();
    for _ in 0..60 {
        app.runtime.frame(1.0 / 60.0);
    }
}

fn pointed_cell_after_scrolling(app: &mut Harness) -> (String, (f32, f32)) {
    app.runtime
        .wheel_xy(SIZE.0 / 2.0, SIZE.1 / 2.0, 0.0, -1_000.0);
    app.settle();
    end_the_wheel_run(app);
    let pointed = app.state().browsing.grid().visible_positions().start + 12;
    let cell = format!("c{pointed}");
    let (x, y) = app.position(&cell);
    (cell, (x, y))
}

fn assert_on_the_pointed_row(app: &Harness, cell: &str, (_, y): (f32, f32)) {
    let [_, top, _, height] = rect_of(app, cell);
    assert!((top..=top + height).contains(&y), "{top} {height} {y}");
}

fn line_ctrl_wheel(app: &mut Harness, (x, y): (f32, f32), ticks: f32) {
    let delta = 1.2_f32.powf(ticks) - 1.0;
    app.runtime.magnify_event(
        MagnifyEvent::new(delta)
            .at(x, y)
            .wheel(true)
            .ticks(Some(ticks)),
    );
    app.settle();
}

#[test]
fn a_notched_ctrl_wheel_steps_the_thumbnail_size_around_the_pointer() {
    let mut app = synthetic(500);
    let (cell, pointer) = pointed_cell_after_scrolling(&mut app);
    assert_eq!(per_row(&app), 5.0);

    line_ctrl_wheel(&mut app, pointer, 1.0);
    assert_eq!(per_row(&app), 4.0);
    assert_on_the_pointed_row(&app, &cell, pointer);
    line_ctrl_wheel(&mut app, pointer, -1.0);
    line_ctrl_wheel(&mut app, pointer, -1.0);

    assert_eq!(per_row(&app), 6.0);
    assert_on_the_pointed_row(&app, &cell, pointer);
}

#[test]
fn several_notches_in_one_ctrl_wheel_event_step_once_each() {
    let mut app = synthetic(500);
    let (cell, pointer) = pointed_cell_after_scrolling(&mut app);

    line_ctrl_wheel(&mut app, pointer, 2.0);

    assert_eq!(per_row(&app), 3.0);
    assert_on_the_pointed_row(&app, &cell, pointer);
}

#[test]
fn a_huge_ctrl_wheel_step_stops_at_the_largest_thumbnails() {
    let mut app = synthetic(500);
    let (_, pointer) = pointed_cell_after_scrolling(&mut app);

    line_ctrl_wheel(&mut app, pointer, 1.0e9);

    assert_eq!(per_row(&app), 2.0);
}

#[test]
fn a_ctrl_wheel_reporting_zero_ticks_scales_by_its_magnification() {
    let mut app = synthetic(500);
    let (_, (x, y)) = pointed_cell_after_scrolling(&mut app);

    app.runtime
        .magnify_event(MagnifyEvent::new(0.1).at(x, y).wheel(true).ticks(Some(0.0)));
    app.settle();

    assert!(
        per_row(&app) < 5.0 && per_row(&app) > 4.0,
        "{}",
        per_row(&app)
    );
}

#[test]
fn a_high_resolution_ctrl_wheel_scales_the_thumbnails_smoothly() {
    let mut app = synthetic(500);
    let (cell, pointer) = pointed_cell_after_scrolling(&mut app);

    line_ctrl_wheel(&mut app, pointer, 0.25);

    assert!(
        per_row(&app) < 5.0 && per_row(&app) > 4.5,
        "{}",
        per_row(&app)
    );
    assert_on_the_pointed_row(&app, &cell, pointer);
}

#[test]
fn a_pinch_scales_the_thumbnails_smoothly_around_the_pointer() {
    let mut app = synthetic(500);
    let (cell, pointer) = pointed_cell_after_scrolling(&mut app);

    for (phase, delta) in [
        (GesturePhase::Began, 0.0),
        (GesturePhase::Moved, 0.1),
        (GesturePhase::Ended, 0.0),
    ] {
        app.runtime.magnify_event(
            MagnifyEvent::new(delta)
                .at(pointer.0, pointer.1)
                .phase(phase),
        );
        app.settle();
    }

    assert!(
        per_row(&app) < 5.0 && per_row(&app) > 4.0,
        "{}",
        per_row(&app)
    );
    assert_on_the_pointed_row(&app, &cell, pointer);
}

#[test]
fn a_trackpad_ctrl_scroll_as_large_as_a_notch_still_scales_smoothly() {
    let mut app = synthetic(500);
    let (cell, pointer) = pointed_cell_after_scrolling(&mut app);

    app.runtime.magnify_event(
        MagnifyEvent::new(40.0 / 200.0)
            .at(pointer.0, pointer.1)
            .wheel(true),
    );
    app.settle();

    assert!(
        per_row(&app) < 4.5 && per_row(&app) > 4.0,
        "{}",
        per_row(&app)
    );
    assert_on_the_pointed_row(&app, &cell, pointer);
}

#[test]
fn a_ctrl_wheel_that_arrives_as_a_wheel_scales_too() {
    let mut app = synthetic(500);
    let (cell, pointer) = pointed_cell_after_scrolling(&mut app);
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };

    app.runtime.wheel_event(
        WheelEvent::new(0.0, 120.0)
            .at(pointer.0, pointer.1)
            .notch(true)
            .mods(ctrl),
    );
    app.settle();

    assert_eq!(per_row(&app), 4.0);
    assert_on_the_pointed_row(&app, &cell, pointer);
}

#[test]
fn a_plain_wheel_still_scrolls_the_grid() {
    let mut app = synthetic(500);
    let offset_before = app.state().browsing.grid().scroll_offset();

    app.runtime.wheel_event(
        WheelEvent::new(0.0, -360.0)
            .at(SIZE.0 / 2.0, SIZE.1 / 2.0)
            .notch(true),
    );
    app.settle();
    end_the_wheel_run(&mut app);

    assert!(app.state().browsing.grid().scroll_offset() > offset_before);
    assert_eq!(per_row(&app), 5.0);
}
