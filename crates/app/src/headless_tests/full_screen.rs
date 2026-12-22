use rune::Key;

use super::*;
use crate::state::{Overlay, ViewMode};

fn full_screen_app() -> Harness {
    let mut app = synthetic(40);
    app.press(Key::Function(11));
    assert!(app.state().window.full_screen());
    app
}

#[test]
fn f11_goes_full_screen_and_back() {
    let mut app = synthetic(40);
    assert!(!app.state().window.full_screen());

    app.press(Key::Function(11));
    assert!(app.state().window.full_screen());
    app.press(Key::Function(11));

    assert!(!app.state().window.full_screen());
}

#[test]
fn escape_leaves_full_screen_when_the_grid_has_nothing_else_open() {
    let mut app = full_screen_app();

    app.press(Key::Escape);

    assert!(!app.state().window.full_screen());
}

#[test]
fn escape_leaves_the_single_view_before_full_screen() {
    let mut app = full_screen_app();
    app.type_text("e");

    app.press(Key::Escape);
    assert_eq!(app.state().browsing.view_mode(), ViewMode::Grid);
    assert!(app.state().window.full_screen());
    app.press(Key::Escape);

    assert!(!app.state().window.full_screen());
}

#[test]
fn escape_closes_a_dialog_before_full_screen() {
    let mut app = full_screen_app();
    app.press(Key::Function(1));
    assert!(matches!(app.state().overlay.top, Overlay::Shortcuts));

    app.press(Key::Escape);
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(app.state().window.full_screen());
    app.press(Key::Escape);

    assert!(!app.state().window.full_screen());
}

#[test]
fn escape_closes_a_menu_before_full_screen() {
    let mut app = full_screen_app();
    app.click("sort");
    assert!(app.state().menus.sort_menu_is_open());

    app.press(Key::Escape);
    assert!(!app.state().menus.sort_menu_is_open());
    assert!(app.state().window.full_screen());
    app.press(Key::Escape);

    assert!(!app.state().window.full_screen());
}

#[test]
fn escape_closes_the_search_before_full_screen() {
    let mut app = full_screen_app();
    app.command_key('f');
    assert!(app.state().browsing.search().is_open());

    app.press(Key::Escape);
    assert!(!app.state().browsing.search().is_open());
    assert!(app.state().window.full_screen());
    app.press(Key::Escape);

    assert!(!app.state().window.full_screen());
}

#[test]
fn full_screen_is_not_remembered_after_a_restart() {
    let app = full_screen_app();

    let reopened = restart(app);

    assert!(!reopened.state().window.full_screen());
}
