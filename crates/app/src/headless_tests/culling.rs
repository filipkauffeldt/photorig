use photorig_core::{Orientation, Rating};
use photorig_meta::read_photo_metadata;
use rune::Key;

use super::*;
use crate::facts::tests::exif_tiff;
use crate::state::ViewMode;
use crate::state::canonical;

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

    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Single { zoomed: true }
    );
    let record = &app.state().photos.records()[1];
    assert_eq!(
        (record.tagged, record.rating),
        (true, Rating::new(3).unwrap())
    );
    app.press(Key::Escape);
    assert_eq!(app.state().browsing.view_mode(), ViewMode::Grid);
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
    let first_visible = app.state().browsing.grid().visible_positions().start;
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
    assert!(app.state().photos.turns_of(0).swaps_sides());
    app.key_with(Key::Left, command());

    assert!(!app.state().photos.turns_of(0).swaps_sides());
}

fn save_and_read_orientation(app: &mut Harness, folder: &TempDir, name: &str) -> Orientation {
    app.runtime.update(|state, _| state.save_before_closing());
    let saved = read_photo_metadata(&folder.path().join(name)).unwrap();
    saved.orientation.expect("the rotation was saved")
}

#[test]
fn rotation_is_saved_beside_the_photo_and_still_applies_after_reopening() {
    let folder = tempfile::tempdir().unwrap();
    let portrait_raw = exif_tiff("NIKON D5", "2026:12:01 10:00:00", 6);
    std::fs::write(folder.path().join("a.NEF"), portrait_raw).unwrap();
    let upright_jpeg = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:01", 1);
    std::fs::write(folder.path().join("b.jpg"), upright_jpeg).unwrap();
    let mut app = open(&folder);

    app.key_with(Key::Right, command());
    app.click("c1");
    app.key_with(Key::Left, command());

    assert_eq!(
        save_and_read_orientation(&mut app, &folder, "a.NEF"),
        Orientation::Rotate180
    );
    assert_eq!(
        save_and_read_orientation(&mut app, &folder, "b.jpg"),
        Orientation::Rotate270
    );
    let sidecar = std::fs::read_to_string(folder.path().join("a.xmp")).unwrap();
    assert!(sidecar.contains("<tiff:Orientation>3</tiff:Orientation>"));
    let mut reopened = open(&folder);
    reopened.wait_until("the saved rotations", |state| {
        state.photos.turns_of(0).swaps_sides() && state.photos.turns_of(1).swaps_sides()
    });
}

#[test]
fn a_moved_photo_leaves_no_rotation_behind_on_the_photo_that_takes_its_place() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON D5", "2026:12:01 10:00:01"),
    ]);
    let elsewhere = tempfile::tempdir().unwrap();
    let mut app = open(&folder);

    app.key_with(Key::Right, command());
    app.runtime.update(|state, _| {
        state.move_selection_to(&canonical(elsewhere.path()));
    });
    app.wait_for_the_file_operation();

    assert_eq!(app.state().photos.orientation_of(0), Orientation::Normal);
}

#[test]
fn a_rotated_photo_keeps_its_rotation_when_an_earlier_photo_moves_out() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON D5", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON D5", "2026:12:01 10:00:02"),
    ]);
    let elsewhere = tempfile::tempdir().unwrap();
    let mut app = open(&folder);

    app.click("c1");
    app.key_with(Key::Right, command());
    app.click("c0");
    app.runtime.update(|state, _| {
        state.move_selection_to(&canonical(elsewhere.path()));
    });
    app.wait_for_the_file_operation();

    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg"]);
    let rotated = app.state().browsing.order().visible()[0];
    let untouched = app.state().browsing.order().visible()[1];
    assert_eq!(
        app.state().photos.orientation_of(rotated),
        Orientation::Rotate90
    );
    assert_eq!(
        app.state().photos.orientation_of(untouched),
        Orientation::Normal
    );
}

#[test]
fn the_footer_toggle_turns_auto_advance_on_and_remembers_it() {
    let mut app = synthetic(10);

    app.click("auto-advance");
    app.type_text("t");

    assert_eq!(app.state().browsing.cursor(), 1);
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

    assert_eq!(app.state().browsing.cursor(), 1);
}

fn opacity_of(app: &Harness, key: &str) -> f32 {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is on screen"))
        .opacity
}

fn point_at(app: &mut Harness, key: &str) {
    let [left, top, width, height] = rect_of(app, key);
    app.runtime
        .pointer_move(left + width / 2.0, top + height / 2.0);
    app.settle();
}

#[test]
fn the_outlined_flag_shows_only_on_the_photo_under_the_pointer() {
    let mut app = synthetic(200);
    app.type_text("t");
    let [tagged, untagged, under_the_pointer] = ["cell-tag0", "cell-tag1", "cell-tag2"];
    let place = rect_of(&app, under_the_pointer);
    assert_eq!(opacity_of(&app, under_the_pointer), 0.0);

    point_at(&mut app, "c2");

    assert_eq!(opacity_of(&app, tagged), 1.0);
    assert_eq!(opacity_of(&app, untagged), 0.0);
    assert_eq!(opacity_of(&app, under_the_pointer), 1.0);
    assert_eq!(rect_of(&app, under_the_pointer), place);
}

#[test]
fn the_filmstrip_and_compare_show_the_outlined_flag_under_the_pointer() {
    let mut app = synthetic(200);
    app.press(Key::Enter);
    assert_eq!(opacity_of(&app, "tag1"), 0.0);
    point_at(&mut app, "s1");
    assert_eq!(opacity_of(&app, "tag1"), 1.0);

    app.press(Key::Escape);
    app.key_with(Key::Right, shift());
    app.type_text("v");
    assert_eq!(opacity_of(&app, "pane-tag1"), 0.0);
    point_at(&mut app, "pane1");
    assert_eq!(opacity_of(&app, "pane-tag1"), 1.0);
}
