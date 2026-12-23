use crate::panels::PanelEdge;
use photorig_core::Action;
use rune::Key;

use super::*;

#[test]
fn the_sidebar_collapses_from_its_toggle_and_reopens_from_the_header() {
    let mut app = synthetic(50);
    let toggle_in_sidebar = app.position("toggle-sidebar");

    app.click("toggle-sidebar");
    assert!(!app.shows("sidebar"));
    let toggle_in_header = app.position("toggle-sidebar");
    assert!(toggle_in_header.1 > 0.0 && toggle_in_header != toggle_in_sidebar);
    assert!(toggle_in_header.0 < app.position("library").0);
    app.click("toggle-sidebar");

    assert!(app.shows("sidebar"));
}

#[test]
fn command_b_toggles_each_panel_and_the_choice_is_remembered() {
    let mut app = synthetic(50);

    app.command_key('b');
    assert!(!app.shows("sidebar") && app.shows("inspector"));
    app.key_with(
        Key::Command('b'),
        rune::Mods {
            shift: true,
            ..command()
        },
    );
    assert!(!app.shows("inspector"));
    assert!(!app.saved_state().panels.sidebar);
    let config = app.config;
    let reopened = synthetic_with_config(50, config);

    assert!(!reopened.shows("sidebar") && !reopened.shows("inspector"));
}

#[test]
fn the_header_button_hides_and_shows_the_metadata_panel() {
    let mut app = synthetic(50);

    app.click("toggle-metadata");
    assert!(!app.shows("inspector"));
    app.click("toggle-metadata");

    assert!(app.shows("inspector"));
}

#[test]
fn a_metadata_panel_opened_to_type_a_caption_is_still_open_after_a_restart() {
    let mut app = synthetic(50);
    app.click("toggle-metadata");

    app.command_key('i');

    assert!(app.shows("inspector"));
    app.runtime.state.save_before_closing();
    let Harness { runtime, config } = app;
    drop(runtime);
    assert!(synthetic_with_config(50, config).shows("inspector"));
}

#[test]
fn tab_hides_the_panels_and_the_grid_takes_the_width() {
    let mut app = synthetic(200);
    let columns_with_panels = app.state().grid_layout().columns;

    app.press(Key::Tab);

    assert!(!app.shows("sidebar") && !app.shows("inspector"));
    assert!(app.state().grid_layout().columns > columns_with_panels);
    app.press(Key::Tab);
    assert_eq!(app.state().grid_layout().columns, columns_with_panels);
}

#[test]
fn no_shortcut_hint_is_shown_outside_the_shortcut_list() {
    let mut app = synthetic(10);
    app.type_text("e");
    let hinted = [
        Action::Ingest,
        Action::Search,
        Action::OpenSettings,
        Action::FocusCaption,
        Action::FocusKeywords,
        Action::TogglePanels,
    ];

    for action in hinted {
        let chord = app.state().keys.label(action).unwrap();
        assert!(!app.shows_text(&chord), "{chord}");
    }

    assert!(!app.shows_text("Panels"));
}

fn drag_handle(app: &mut Harness, key: &str, (dx, dy): (f32, f32)) {
    let (x, y) = app.position(key);
    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.runtime.pointer_move(x + dx / 2.0, y + dy / 2.0);
    app.runtime.pointer_move(x + dx, y + dy);
    app.runtime.pointer_up(x + dx, y + dy);
    app.settle();
}

fn width_of(app: &Harness, key: &str) -> f32 {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"))
        .rect[2]
}

fn height_of(app: &Harness, key: &str) -> f32 {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"))
        .rect[3]
}

#[test]
fn dragging_the_sidebar_edge_resizes_it_within_limits_and_remembers_it() {
    let mut app = synthetic(50);
    assert_eq!(
        width_of(&app, "sidebar"),
        PanelEdge::Sidebar.default_length()
    );

    drag_handle(&mut app, "resize-sidebar", (60.0, 0.0));
    assert_eq!(
        width_of(&app, "sidebar"),
        PanelEdge::Sidebar.default_length() + 60.0
    );
    let saved_width = app.saved_state().panels.length_of(PanelEdge::Sidebar);
    assert_eq!(saved_width, 292.0);
    drag_handle(&mut app, "resize-sidebar", (-900.0, 0.0));

    assert_eq!(
        width_of(&app, "sidebar"),
        *PanelEdge::Sidebar.lengths().start()
    );
}

#[test]
fn dragging_the_metadata_edge_toward_the_grid_widens_the_inspector_and_shrinks_the_grid() {
    let mut app = synthetic(50);
    let grid_before = width_of(&app, "grid");

    drag_handle(&mut app, "resize-metadata", (-80.0, 0.0));

    assert_eq!(
        width_of(&app, "inspector"),
        PanelEdge::Metadata.default_length() + 80.0
    );
    assert!(width_of(&app, "grid") < grid_before);
}

#[test]
fn the_filmstrip_grows_when_its_edge_is_dragged_up_and_its_thumbnails_scale() {
    let mut app = synthetic(50);
    app.type_text("e");
    let strip_before = height_of(&app, "filmstrip");
    let frame_before = height_of(&app, "s0");

    drag_handle(&mut app, "resize-filmstrip", (0.0, -50.0));

    assert_eq!(height_of(&app, "filmstrip"), strip_before + 50.0);
    assert!(height_of(&app, "s0") > frame_before + 40.0);
}

#[test]
fn a_double_click_on_an_edge_puts_the_panel_back() {
    let mut app = synthetic(50);
    drag_handle(&mut app, "resize-sidebar", (50.0, 0.0));

    app.click("resize-sidebar");
    app.click("resize-sidebar");

    assert_eq!(
        width_of(&app, "sidebar"),
        PanelEdge::Sidebar.default_length()
    );
}

#[test]
fn panel_sizes_come_back_after_a_restart() {
    let mut app = synthetic(50);
    drag_handle(&mut app, "resize-sidebar", (40.0, 0.0));
    drag_handle(&mut app, "resize-metadata", (-30.0, 0.0));
    let Harness { runtime, config } = app;
    drop(runtime);

    let restarted = synthetic_with_config(50, config);

    assert_eq!(
        width_of(&restarted, "sidebar"),
        PanelEdge::Sidebar.default_length() + 40.0
    );
    assert_eq!(
        width_of(&restarted, "inspector"),
        PanelEdge::Metadata.default_length() + 30.0
    );
}

#[test]
fn a_collapsed_sidebar_has_no_edge_to_drag() {
    let mut app = synthetic(50);

    app.click("toggle-sidebar");

    assert!(!app.shows("resize-sidebar"));
}
