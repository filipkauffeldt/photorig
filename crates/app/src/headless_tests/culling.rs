use cull_core::Rating;
use rune::Key;

use super::*;
use crate::state::ViewMode;

fn is_on_screen(harness: &Harness, key: &str) -> bool {
    harness
        .runtime
        .find(key)
        .is_some_and(|(_, y)| (0.0..SIZE.1).contains(&y))
}

#[test]
fn keys_move_cull_and_open_the_single_view() {
    let mut app = synthetic(200);

    app.press(Key::Right);
    app.type_text("t");
    app.type_text("3");
    app.press(Key::Enter);
    app.type_text("z");

    assert_eq!(app.state().view_mode, ViewMode::Single { zoomed: true });
    let record = &app.state().records[1];
    assert_eq!((record.tagged, record.rating), (true, Rating(3)));
    app.press(Key::Escape);
    assert_eq!(app.state().view_mode, ViewMode::Grid);
}

#[test]
fn the_grid_follows_the_cursor_and_returns_to_it_from_the_single_view() {
    let mut app = synthetic(10_000);

    app.press(Key::End);
    assert!(is_on_screen(&app, "c9999"));
    app.press(Key::Enter);
    app.press(Key::Left);
    app.press(Key::Escape);

    assert!(is_on_screen(&app, "c9998"));
}

#[test]
fn a_trip_to_the_single_view_leaves_the_grid_where_it_was() {
    let mut app = synthetic(1_000);
    app.runtime
        .wheel_xy(SIZE.0 / 2.0, SIZE.1 / 2.0, 0.0, -2_000.0);
    app.settle();
    let first_visible = app.state().grid.visible_positions.start;
    let cell = format!("c{}", first_visible + 8);
    app.click(&cell);
    let position = app.runtime.find(&cell);

    app.press(Key::Enter);
    app.press(Key::Escape);

    assert!(first_visible > 0);
    assert_eq!(app.runtime.find(&cell), position);
}

#[test]
fn mounts_and_decodes_only_what_is_near_the_viewport() {
    let mut app = synthetic(10_000);

    app.press(Key::End);
    app.press(Key::Home);

    assert!(app.shows("c0") && !app.shows("c5000"));
    assert!(app.state().thumbnails.usage().textures < 400);
}

#[test]
fn rotate_turns_the_selected_photos_both_ways() {
    let mut app = synthetic(10);

    app.key_with(Key::Right, command());
    assert!(app.state().turns_of(0).swaps_sides());
    app.key_with(Key::Left, command());

    assert!(!app.state().turns_of(0).swaps_sides());
}

#[test]
fn the_footer_toggle_turns_auto_advance_on_and_remembers_it() {
    let mut app = synthetic(10);

    app.click("auto-advance");
    app.type_text("t");

    assert_eq!(app.state().cursor, 1);
    assert!(app.saved_settings().contains("auto_advance = true"));
}

#[test]
fn save_and_next_moves_on_outside_a_text_field() {
    let mut app = synthetic(10);

    app.key_with(
        Key::Right,
        rune::Mods {
            alt: true,
            ..rune::Mods::default()
        },
    );

    assert_eq!(app.state().cursor, 1);
}
