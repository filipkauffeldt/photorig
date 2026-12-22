use photorig_core::{ColorLabel, Rating};
use rune::Key;

use super::*;

#[test]
fn a_click_selects_a_cell() {
    let mut app = synthetic(50);

    app.click("c7");

    assert_eq!(app.state().browsing.cursor(), 7);
}

#[test]
fn the_focused_photo_stays_part_of_the_selection() {
    let mut app = synthetic(50);
    app.click("c2");
    app.click_holding("c5", command());

    app.click_holding("c5", command());

    assert_eq!(
        (app.state().browsing.cursor(), app.selected()),
        (2, vec![2])
    );
}

#[test]
fn a_click_selects_one_and_shift_click_selects_the_range() {
    let mut app = synthetic(50);

    app.click("c2");
    assert_eq!(app.selected(), [2]);
    app.click_holding("c7", shift());

    assert_eq!(app.selected(), [2, 3, 4, 5, 6, 7]);
    assert_eq!(app.state().browsing.cursor(), 7);
}

#[test]
fn command_click_adds_and_removes_single_photos() {
    let mut app = synthetic(50);

    app.click("c2");
    app.click_holding("c5", command());
    app.click_holding("c9", command());
    app.click_holding("c5", command());

    assert_eq!(app.selected(), [2, 9]);
}

#[test]
fn shift_arrows_extend_from_the_anchor_and_back() {
    let mut app = synthetic(50);
    app.click("c6");

    app.key_with(Key::Right, shift());
    app.key_with(Key::Right, shift());
    assert_eq!(app.selected(), [6, 7, 8]);
    app.key_with(Key::Down, shift());
    assert_eq!(app.selected(), (6..=13).collect::<Vec<_>>());
    app.key_with(Key::Left, shift());
    app.key_with(Key::Up, shift());

    assert_eq!(app.selected(), [6, 7]);
    app.press(Key::Right);
    assert_eq!(app.selected(), [8]);
}

#[test]
fn tag_rating_and_label_apply_to_the_whole_selection() {
    let mut app = synthetic(50);
    app.click("c1");
    app.click_holding("c3", shift());

    app.type_text("t");
    app.type_text("4");
    app.command_key('1');

    for record in &app.state().photos.records()[1..=3] {
        assert_eq!(
            (record.tagged, record.rating, record.label),
            (true, Rating::new(4).unwrap(), Some(ColorLabel::Red))
        );
    }
    assert!(!app.state().photos.records()[0].tagged && !app.state().photos.records()[4].tagged);
}

#[test]
fn command_a_selects_all_and_command_d_selects_none() {
    let mut app = synthetic(50);

    app.command_key('a');
    assert_eq!(app.state().browsing.selection().len(), 50);
    app.command_key('d');

    assert_eq!(app.state().browsing.selection().len(), 0);
    assert!(app.shows_text("50 photos · 0 tagged · 0 selected"));
}

#[test]
fn shift_click_in_the_filmstrip_extends_the_selection() {
    let mut app = synthetic(50);
    app.type_text("e");

    app.click_holding("s3", shift());

    assert_eq!(app.selected(), [0, 1, 2, 3]);
}

fn photos_opened_in_memory(app: &Harness) -> Vec<usize> {
    let state = app.state();
    (0..state.photos.image_count())
        .filter(|&index| state.metadata.is_open(state.photos.records()[index].id))
        .collect()
}

#[test]
fn a_range_selected_with_the_inspector_closed_opens_only_the_photos_the_cursor_visited() {
    let mut app = synthetic(50);
    app.runtime
        .update(|state, transaction| state.toggle_metadata_panel(transaction));
    assert!(!app.state().settings.panels.metadata);

    app.click("c2");
    app.click_holding("c7", shift());

    assert_eq!(app.selected(), [2, 3, 4, 5, 6, 7]);
    assert_eq!(photos_opened_in_memory(&app), [0, 2, 7]);
}

#[test]
fn opening_the_inspector_loads_the_metadata_of_the_selected_range() {
    let mut app = synthetic(50);
    app.runtime
        .update(|state, transaction| state.toggle_metadata_panel(transaction));
    app.click("c2");
    app.click_holding("c7", shift());

    app.runtime
        .update(|state, transaction| state.toggle_metadata_panel(transaction));

    assert_eq!(photos_opened_in_memory(&app), [0, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn a_range_selected_with_the_inspector_open_opens_every_selected_photo() {
    let mut app = synthetic(50);

    app.click("c2");
    app.click_holding("c7", shift());

    assert_eq!(photos_opened_in_memory(&app), [0, 2, 3, 4, 5, 6, 7]);
}
