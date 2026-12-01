use cull_core::Action;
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
    assert!(app.saved_settings().contains("sidebar = false"));
    let config = app.config;
    let reopened = launch_with_config(Options::default(), config);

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
