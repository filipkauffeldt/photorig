use rune::{Key, WheelEvent};

use super::*;
use crate::state::{Overlay, ViewMode};

#[test]
fn e_and_g_switch_between_single_view_and_grid() {
    let mut app = synthetic(50);

    app.type_text("e");
    assert!(app.shows("filmstrip"));
    app.type_text("g");

    assert!(app.shows("grid"));
}

#[test]
fn the_segmented_control_switches_views() {
    let mut app = synthetic(50);

    app.click_view("Single");
    assert!(app.shows("filmstrip"));
    app.click_view("Compare");
    assert!(app.shows("compare"));
    app.click_view("Grid");

    assert!(app.shows("grid"));
}

#[test]
fn compare_shows_the_selection_and_arrows_move_the_active_pane() {
    let mut app = synthetic(50);
    app.click("c3");
    app.click_holding("c5", command());
    app.click_holding("c9", command());
    app.click_holding("c3", command());
    app.click_holding("c3", command());

    app.type_text("v");
    assert!(app.shows("pane3") && app.shows("pane5") && app.shows("pane9"));
    app.press(Key::Right);
    assert_eq!(app.state().browsing.cursor(), 5);
    app.type_text("t");

    assert!(app.state().photos.records()[5].tagged);
    assert!(!app.state().photos.records()[3].tagged && !app.state().photos.records()[9].tagged);
    assert_eq!(app.selected(), [3, 5, 9]);
}

#[test]
fn shift_arrows_leave_the_selection_alone_while_comparing() {
    let mut app = synthetic(50);
    app.type_text("v");

    app.key_with(Key::Right, shift());

    assert_eq!(app.selected(), [0]);
}

#[test]
fn comparing_one_photo_pairs_it_with_the_next() {
    let mut app = synthetic(50);

    app.type_text("v");

    assert!(app.shows("pane0") && app.shows("pane1") && !app.shows("pane2"));
    app.click("pane1");
    assert_eq!(app.state().browsing.cursor(), 1);
    app.press(Key::Escape);
    assert_eq!(app.state().browsing.view_mode(), ViewMode::Grid);
}

const TYPICAL_FILE_NAME_WIDTH: f32 = 80.0;

#[test]
fn portrait_photos_get_narrow_frames_whose_marks_stay_inside() {
    let mut app = synthetic(20);
    app.runtime.update(|state, _| {
        state.resize_panel(
            crate::settings::PanelEdge::Filmstrip,
            crate::theme::size::STRIP_BEFORE_DENSER,
        );
    });
    app.click("c3");
    app.type_text("t");
    app.type_text("5");
    app.command_key('1');

    app.type_text("e");
    app.wait_until("the portrait thumbnail", |state| {
        state
            .thumbnails
            .peek(3)
            .is_some_and(|texture| texture.size().0 > 0)
    });
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();

    let [portrait_left, _, portrait_width, _] = rect_of(&app, "s3");
    let [_, _, landscape_width, _] = rect_of(&app, "s4");
    assert!(portrait_width < landscape_width * 0.5);
    let [mark_left, _, mark_width, _] = rect_of(&app, "tag3");
    assert!(mark_left + mark_width <= portrait_left + portrait_width + 0.5);
    let [stars_left, _, stars_width, _] = rect_of(&app, "strip-stars3");
    let [dot_left, _, dot_width, _] = rect_of(&app, "strip-dot3");
    assert!(dot_left - (stars_left + stars_width) >= 3.0);
    assert!(mark_left - (dot_left + dot_width) >= 3.0);
}

#[test]
fn a_typical_file_name_keeps_its_room_beside_five_stars_and_a_label() {
    let mut app = synthetic(20);
    app.click("c0");
    app.type_text("5");
    app.command_key('1');

    let [name_left, _, name_width, _] = rect_of(&app, "name0");
    let [marks_left, _, _, _] = rect_of(&app, "marks0");

    assert!(name_width >= TYPICAL_FILE_NAME_WIDTH, "{name_width}");
    assert!(marks_left >= name_left + name_width);
}

#[test]
fn zoom_keys_step_the_photo_in_the_single_view() {
    let mut app = synthetic(5);
    app.type_text("e");
    app.wait_for_the_shown_picture();

    app.command_key('=');
    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Single { zoomed: true }
    );
    app.command_key('-');

    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Single { zoomed: false }
    );
}

#[test]
fn question_mark_and_f1_open_the_shortcut_list_and_it_swallows_keys() {
    let mut app = synthetic(5);

    app.key_with(Key::Text("?".into()), shift());
    assert!(app.shows("shortcuts"));
    app.type_text("t");
    assert!(!app.state().photos.records()[0].tagged);
    app.press(Key::Escape);
    assert!(!app.shows("shortcuts"));
    app.press(Key::Function(1));
    app.press(Key::Function(1));

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

fn wheel_over(app: &mut Harness, key: &str, dy: f32, notch: bool) {
    let (x, y) = app.position(key);
    app.runtime
        .wheel_event(WheelEvent::new(0.0, dy).at(x, y).notch(notch));
    app.settle();
}

#[test]
fn the_wheel_moves_through_the_photos_one_notch_at_a_time_at_fit() {
    let mut app = synthetic(10);
    app.type_text("e");

    wheel_over(&mut app, "stage", -120.0, true);
    wheel_over(&mut app, "stage", -120.0, true);
    assert_eq!(app.state().browsing.cursor(), 2);
    wheel_over(&mut app, "stage", 120.0, true);

    assert_eq!(app.state().browsing.cursor(), 1);
    wheel_over(&mut app, "stage", 120.0, true);
    wheel_over(&mut app, "stage", 120.0, true);
    assert_eq!(app.state().browsing.cursor(), 0);
}

#[test]
fn trackpad_deltas_add_up_before_the_wheel_moves_a_photo() {
    let mut app = synthetic(10);
    app.type_text("e");

    for _ in 0..2 {
        wheel_over(&mut app, "stage", -35.0, false);
    }
    assert_eq!(app.state().browsing.cursor(), 0);
    wheel_over(&mut app, "stage", -35.0, false);
    assert_eq!(app.state().browsing.cursor(), 1);
    wheel_over(&mut app, "stage", -3000.0, false);

    assert_eq!(app.state().browsing.cursor(), 2);
}

#[test]
fn the_wheel_stays_inside_the_filter_and_saves_the_open_field() {
    let mut app = synthetic(10);
    for tagged in [2, 5] {
        app.click(&format!("c{tagged}"));
        app.type_text("t");
    }
    app.click("filter-untagged");
    app.click("c2");
    app.type_text("e");
    app.command_key('i');
    app.type_text("Kickoff ");

    wheel_over(&mut app, "stage", -120.0, true);

    assert_eq!(app.state().browsing.cursor(), 5);
    app.runtime.update(|state, _| state.save_before_closing());
    let first = app.state().photos.records()[2].id;
    let saved = app.state().metadata.fields(first).unwrap();
    assert!(saved.description.as_deref().unwrap().contains("Kickoff"));
}

#[test]
fn the_filmstrip_wheel_still_moves_through_the_photos_while_zoomed() {
    let mut app = synthetic(10);
    app.type_text("e");
    app.wait_for_the_shown_picture();
    app.command_key('=');
    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Single { zoomed: true }
    );

    wheel_over(&mut app, "filmstrip", -120.0, true);

    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn the_wheel_over_the_filmstrip_moves_through_the_photos() {
    let mut app = synthetic(10);
    app.type_text("e");

    wheel_over(&mut app, "filmstrip", -120.0, true);

    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn the_wheel_in_the_grid_still_scrolls_it() {
    let mut app = synthetic(500);

    wheel_over(&mut app, "grid", -300.0, true);

    assert_eq!(app.state().browsing.cursor(), 0);
    assert!(app.state().browsing.grid().scroll_offset() > 0.0);
}
