use rune::{Key, MagnifyEvent, WheelEvent};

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
    let under_pointer = app.state().grid.visible_positions.start + 12;
    app.runtime.update(move |state, _| {
        state.cursor = under_pointer;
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

    app.runtime
        .magnify_event(MagnifyEvent::new(0.4).at(x, y).wheel(true));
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
