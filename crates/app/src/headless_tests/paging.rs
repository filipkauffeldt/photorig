use rune::Key;

use super::*;
use crate::state::ViewMode;

const COLUMNS: usize = 5;
const ROWS_PER_PAGE: usize = 5;
const PAGE: usize = COLUMNS * ROWS_PER_PAGE;

fn grid_of(photos: u32) -> Harness {
    let app = synthetic(photos);
    let layout = app.state().grid_layout();
    assert_eq!(layout.columns, COLUMNS);
    assert_eq!(
        (app.state().browsing.grid().height() / layout.row_height) as usize,
        ROWS_PER_PAGE
    );
    app
}

fn top_of_cell(app: &Harness, index: usize) -> f32 {
    rect_of(app, &format!("c{index}"))[1]
}

#[test]
fn page_down_moves_a_screenful_of_rows_down_in_the_same_column() {
    let mut app = grid_of(100);
    app.click("c1");

    app.press(Key::PageDown);
    assert_eq!(app.selected(), [1 + PAGE]);
    app.press(Key::PageDown);

    assert_eq!(app.selected(), [1 + 2 * PAGE]);
}

#[test]
fn page_up_moves_a_screenful_of_rows_back_up() {
    let mut app = grid_of(100);
    app.click("c2");
    app.press(Key::PageDown);
    app.press(Key::PageDown);

    app.press(Key::PageUp);

    assert_eq!(app.selected(), [2 + PAGE]);
}

#[test]
fn the_cursor_row_stays_where_it_sat_on_the_screen() {
    let mut app = grid_of(100);
    app.click("c5");
    let before = top_of_cell(&app, 5);

    app.press(Key::PageDown);

    assert_eq!(top_of_cell(&app, 5 + PAGE), before);
    app.press(Key::PageUp);
    assert_eq!(top_of_cell(&app, 5), before);
}

#[test]
fn paging_stops_at_the_first_and_last_photo() {
    let mut app = grid_of(60);
    app.click("c6");

    app.press(Key::PageUp);
    assert_eq!(app.selected(), [0]);
    app.press(Key::PageDown);
    app.press(Key::PageDown);
    assert_eq!(app.selected(), [2 * PAGE]);
    app.press(Key::PageDown);

    assert_eq!(app.selected(), [59]);
}

#[test]
fn shift_page_down_and_up_extend_the_selection_from_the_anchor() {
    let mut app = grid_of(100);
    app.click("c3");

    app.key_with(Key::PageDown, shift());
    assert_eq!(app.selected(), (3..=3 + PAGE).collect::<Vec<_>>());
    app.key_with(Key::PageUp, shift());

    assert_eq!(app.selected(), [3]);
}

#[test]
fn page_keys_are_next_and_previous_photo_in_the_single_view() {
    let mut app = grid_of(100);
    app.click("c7");
    app.type_text("e");

    app.press(Key::PageDown);
    assert_eq!(app.state().browsing.cursor(), 8);
    app.press(Key::PageUp);
    app.press(Key::PageUp);

    assert_eq!(app.state().browsing.cursor(), 6);
    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Single { zoomed: false }
    );
}

#[test]
fn page_keys_move_the_active_pane_while_comparing() {
    let mut app = grid_of(100);
    app.click("c2");
    app.click_holding("c4", shift());
    app.type_text("v");
    assert_eq!(app.state().browsing.cursor(), 4);

    app.press(Key::PageUp);
    assert_eq!(app.state().browsing.cursor(), 3);
    app.press(Key::PageUp);
    app.press(Key::PageUp);
    assert_eq!(app.state().browsing.cursor(), 2);
    app.press(Key::PageDown);

    assert_eq!(app.state().browsing.cursor(), 3);
    assert_eq!(app.selected(), [2, 3, 4]);
}
