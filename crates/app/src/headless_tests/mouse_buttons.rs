use rune::PointerButton;

use super::*;
use crate::state::Overlay;

fn press_mouse_button(app: &mut Harness, button: PointerButton) {
    let (x, y) = (SIZE.0 / 2.0, SIZE.1 / 2.0);
    app.runtime.pointer_move(x, y);
    app.runtime.button_down(x, y, button);
    app.runtime.button_up(x, y, button);
    app.settle();
}

fn compare_three_photos(app: &mut Harness) {
    app.click("c3");
    app.click_holding("c5", command());
    app.click_holding("c9", command());
    app.type_text("v");
}

#[test]
fn back_and_forward_move_through_the_photos_in_single_view() {
    let mut app = synthetic(50);
    app.type_text("e");

    press_mouse_button(&mut app, PointerButton::Forward);
    press_mouse_button(&mut app, PointerButton::Forward);
    assert_eq!(app.state().browsing.cursor(), 2);
    press_mouse_button(&mut app, PointerButton::Back);

    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn back_and_forward_move_the_active_pane_in_compare() {
    let mut app = synthetic(50);
    compare_three_photos(&mut app);
    assert_eq!(app.state().browsing.cursor(), 9);

    press_mouse_button(&mut app, PointerButton::Back);
    assert_eq!(app.state().browsing.cursor(), 5);
    press_mouse_button(&mut app, PointerButton::Back);
    assert_eq!(app.state().browsing.cursor(), 3);
    press_mouse_button(&mut app, PointerButton::Forward);

    assert_eq!(app.state().browsing.cursor(), 5);
    assert_eq!(app.selected(), [3, 5, 9]);
}

#[test]
fn back_and_forward_move_the_cursor_in_the_grid() {
    let mut app = synthetic(50);

    press_mouse_button(&mut app, PointerButton::Forward);
    assert_eq!(app.state().browsing.cursor(), 1);
    press_mouse_button(&mut app, PointerButton::Back);
    press_mouse_button(&mut app, PointerButton::Back);

    assert_eq!(app.state().browsing.cursor(), 0);
}

#[test]
fn back_and_forward_follow_the_sort_order_like_the_arrow_keys() {
    let mut app = synthetic(50);
    app.press(Key::End);
    let last = app.state().browsing.cursor();
    app.press(Key::Left);
    let before_last = app.state().browsing.cursor();

    press_mouse_button(&mut app, PointerButton::Forward);
    assert_eq!(app.state().browsing.cursor(), last);
    press_mouse_button(&mut app, PointerButton::Forward);
    assert_eq!(app.state().browsing.cursor(), last);
    press_mouse_button(&mut app, PointerButton::Back);

    assert_eq!(app.state().browsing.cursor(), before_last);
}

#[test]
fn back_and_forward_leave_an_open_dialog_alone() {
    let mut app = synthetic(50);
    app.type_text("e");
    app.runtime
        .update(|state, _| state.overlay.top = Overlay::Shortcuts);
    app.settle();

    press_mouse_button(&mut app, PointerButton::Forward);

    assert_eq!(app.state().browsing.cursor(), 0);
}
