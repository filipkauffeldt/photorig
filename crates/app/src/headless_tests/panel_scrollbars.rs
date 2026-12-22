use std::collections::HashSet;

use photorig_core::Action;
use rune::WheelEvent;

use super::grid_scrollbar::advance;
use super::upload::{mounted_job_rows, queue_of_queued_jobs};
use super::*;

fn open_keyboard_settings(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.apply(Action::OpenKeymapEditor, transaction);
    });
    app.settle();
}

fn bar_part(app: &Harness, pane: &str, part: &str) -> rune::ElementInfo {
    let area = format!("{pane}-scroll-area");
    app.runtime
        .elements()
        .into_iter()
        .find(|element| {
            element.key.as_deref() == Some(part) && element.path.contains(area.as_str())
        })
        .unwrap_or_else(|| panic!("no {part:?} in {area:?}"))
}

fn bar_opacity(app: &Harness, pane: &str) -> f32 {
    bar_part(app, pane, "scroll-bar").opacity
}

fn wheel_over(app: &mut Harness, pane: &str, delta_y: f32) {
    let (x, y) = app.position(pane);
    app.runtime
        .wheel_event(WheelEvent::new(0.0, delta_y).at(x, y).notch(true));
    app.settle();
}

#[test]
fn a_settings_list_that_overflows_shows_its_bar_while_scrolling_then_fades_it() {
    let mut app = synthetic(5);
    open_keyboard_settings(&mut app);
    advance(&mut app, 0.5);
    assert_eq!(bar_opacity(&app, "bindings"), 0.0);

    wheel_over(&mut app, "bindings", -200.0);
    advance(&mut app, 0.5);
    assert!(bar_opacity(&app, "bindings") > 0.99);
    advance(&mut app, 1.5);

    assert_eq!(bar_opacity(&app, "bindings"), 0.0);
}

#[test]
fn hovering_a_settings_list_shows_its_bar_and_leaving_it_hides_it_again() {
    let mut app = synthetic(5);
    open_keyboard_settings(&mut app);
    let (x, y) = app.position("bindings");

    app.runtime.pointer_move(x, y);
    advance(&mut app, 0.5);
    let hovered = bar_opacity(&app, "bindings");
    app.runtime.pointer_move(5.0, 5.0);
    advance(&mut app, 1.5);

    assert!(hovered > 0.99, "{hovered}");
    assert_eq!(bar_opacity(&app, "bindings"), 0.0);
}

#[test]
fn a_pane_whose_content_fits_has_no_thumb() {
    let options = Options {
        synthetic_count: 5,
        ..Options::default()
    };
    let config = tempfile::tempdir().unwrap();
    let mut app = launch_in_a_window(options, config, (SIZE.0, 1400.0));
    advance(&mut app, 0.3);

    assert_eq!(bar_part(&app, "sidebar", "thumb").rect[3], 0.0);
    assert_eq!(bar_part(&app, "inspector-scroll", "thumb").rect[3], 0.0);
}

#[test]
fn the_bar_sits_over_the_right_edge_without_narrowing_the_list() {
    let mut app = synthetic(5);
    open_keyboard_settings(&mut app);
    wheel_over(&mut app, "bindings", -200.0);
    advance(&mut app, 0.5);

    let list = rect_of(&app, "bindings");
    let [thumb_left, _, thumb_width, _] = bar_part(&app, "bindings", "thumb").rect;
    let area = rect_of(&app, "bindings-scroll-area");

    assert_eq!(area[2], list[2]);
    assert!(thumb_left + thumb_width <= list[0] + list[2] + 0.5);
    assert!(thumb_left >= list[0] + list[2] - 16.0);
}

#[test]
fn every_scroll_pane_on_screen_has_its_own_area_even_with_a_dialog_over_the_window() {
    let mut app = synthetic(5);
    open_keyboard_settings(&mut app);

    let areas: Vec<String> = (app.runtime.elements().into_iter())
        .filter_map(|element| element.key)
        .filter(|key| key.ends_with("-scroll-area"))
        .collect();
    let unique: HashSet<&String> = areas.iter().collect();

    assert_eq!(areas.len(), unique.len(), "{areas:?}");
    for pane in ["sidebar", "inspector-scroll", "bindings"] {
        assert!(areas.contains(&format!("{pane}-scroll-area")), "{pane}");
    }
}

#[test]
fn a_long_upload_queue_scrolls_under_its_own_bar_without_cutting_the_rows() {
    let mut app = synthetic(5);
    queue_of_queued_jobs(&mut app, 500);
    app.click("nav-uploads");
    advance(&mut app, 0.5);
    assert_eq!(bar_opacity(&app, "upload-jobs"), 0.0);

    wheel_over(&mut app, "upload-jobs", -300.0);
    advance(&mut app, 0.5);

    assert!(bar_opacity(&app, "upload-jobs") > 0.99);
    let list = rect_of(&app, "upload-jobs");
    let row = rect_of(&app, "job499");
    assert!(row[0] >= list[0] && row[0] + row[2] <= list[0] + list[2] + 0.5);
    assert!(mounted_job_rows(&app) < 40);
}
