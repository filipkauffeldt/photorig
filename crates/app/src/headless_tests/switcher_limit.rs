use rune::Key;

use super::*;
use crate::state::SettingsTab;

const SLIDER: &str = "switcher-limit-slider";
const BOX: &str = "switcher-limit";
const BOX_TYPING: &str = "switcher-limit-typing";

fn display_settings() -> Harness {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click(SettingsTab::Display.key());
    app
}

fn maximum(app: &Harness) -> usize {
    app.state()
        .settings
        .general
        .folders_in_switcher
        .most_views()
}

fn box_text(app: &Harness) -> String {
    app.state()
        .overlay
        .settings_window()
        .unwrap()
        .switcher_limit
        .text
        .clone()
}

fn ring_is_on(app: &Harness, key: &str) -> bool {
    (app.runtime.elements().into_iter())
        .find(|element| element.focused && element.focus_visible)
        .and_then(|element| element.key)
        .as_deref()
        == Some(key)
}

fn knob_position(app: &Harness) -> f32 {
    let [left, _, width, _] = rect_of(app, SLIDER);
    let knob = (app.runtime.elements().into_iter())
        .find(|element| {
            element.key.as_deref() == Some("knob") && element.path.contains("switcher-limit-slider")
        })
        .expect("the slider draws a knob")
        .rect;
    (knob[0] - left) / (width - knob[2])
}

fn move_the_ring_to(app: &mut Harness, key: &str) {
    app.press(Key::Right);
    for _ in 0..8 {
        if ring_is_on(app, key) {
            return;
        }
        app.press(Key::Down);
    }
    assert!(ring_is_on(app, key), "the ring never reached {key}");
}

impl Harness {
    fn click_slider_at(&mut self, share_along: f32) {
        let [left, top, width, height] = rect_of(self, SLIDER);
        let along = (width - 2.0) * share_along + 1.0;
        self.click_at((left + along, top + height / 2.0));
    }

    fn type_in_the_limit_box(&mut self, typed: &str) {
        self.click(BOX_TYPING);
        self.command_key('a');
        self.type_text(typed);
    }
}

#[test]
fn the_switcher_section_replaces_the_dropdown_with_a_slider_and_a_number_box() {
    let app = display_settings();

    assert!(app.shows_text("Switcher") && app.shows_text("Maximum"));
    assert!(!app.shows_text("Folders in switcher"));
    assert!(app.shows(SLIDER) && app.shows(BOX));
    assert_eq!(box_text(&app), "5");
}

#[test]
fn clicking_the_far_ends_of_the_slider_sets_ten_and_two_and_the_box_follows() {
    let mut app = display_settings();

    app.click_slider_at(1.0);
    assert_eq!((maximum(&app), box_text(&app)), (10, "10".to_owned()));
    app.click_slider_at(0.0);

    assert_eq!((maximum(&app), box_text(&app)), (2, "2".to_owned()));
    assert!(app.saved_settings().contains("folders_in_switcher = 2"));
}

#[test]
fn typing_a_number_from_two_to_ten_sets_the_maximum_at_once() {
    let mut app = display_settings();

    app.type_in_the_limit_box("8");

    assert_eq!(maximum(&app), 8);
    assert_eq!(box_text(&app), "8");
}

#[test]
fn the_slider_moves_to_the_number_typed() {
    let mut app = display_settings();

    app.type_in_the_limit_box("10");
    let at_ten = knob_position(&app);
    app.type_in_the_limit_box("2");
    let at_two = knob_position(&app);
    app.type_in_the_limit_box("6");

    assert!(at_ten > 0.99 && at_two < 0.01);
    assert!((knob_position(&app) - 0.5).abs() < 0.01);
}

#[test]
fn numbers_the_switcher_cannot_hold_go_back_to_the_current_value_when_enter_is_pressed() {
    for refused in ["11", "35", "1", "0", "all", "All", "", "abc"] {
        let mut app = display_settings();
        app.type_in_the_limit_box("7");

        app.type_in_the_limit_box(refused);
        app.press(Key::Enter);

        assert_eq!(maximum(&app), 7, "{refused:?}");
        assert_eq!(box_text(&app), "7", "{refused:?}");
    }
}

#[test]
fn a_refused_number_goes_back_to_the_current_value_when_the_box_loses_focus() {
    let mut app = display_settings();

    app.type_in_the_limit_box("35");
    app.click("tab-general");

    assert_eq!(maximum(&app), 5);
    assert_eq!(box_text(&app), "5");
}

#[test]
fn the_maximum_is_kept_after_closing_and_reopening_settings() {
    let mut app = display_settings();
    app.click_slider_at(1.0);
    app.press(Key::Escape);
    app.press(Key::Escape);

    app.command_key(',');
    app.click(SettingsTab::Display.key());

    assert_eq!(box_text(&app), "10");
}

#[test]
fn the_arrow_keys_move_the_slider_and_at_its_end_hand_over_to_the_number_box() {
    let mut app = display_settings();
    move_the_ring_to(&mut app, SLIDER);

    app.press(Key::Right);
    assert_eq!(maximum(&app), 6);
    app.press(Key::Left);
    app.press(Key::Left);
    assert_eq!(maximum(&app), 4);
    for _ in 0..6 {
        app.press(Key::Right);
    }
    assert_eq!(maximum(&app), 10);
    assert_eq!(box_text(&app), "10");
    assert!(ring_is_on(&app, SLIDER));
    app.press(Key::Right);

    assert!(ring_is_on(&app, BOX));
    assert_eq!(maximum(&app), 10);
}

#[test]
fn the_left_arrow_at_the_slider_start_goes_back_to_the_tabs() {
    let mut app = display_settings();
    move_the_ring_to(&mut app, SLIDER);
    for _ in 0..8 {
        app.press(Key::Left);
    }
    assert_eq!(maximum(&app), 2);

    app.press(Key::Left);

    assert!(ring_is_on(&app, "tab-display"));
}

#[test]
fn enter_on_the_number_box_starts_typing_and_enter_again_applies_it() {
    let mut app = display_settings();
    move_the_ring_to(&mut app, SLIDER);
    for _ in 0..6 {
        app.press(Key::Right);
    }
    assert!(ring_is_on(&app, BOX));

    app.press(Key::Enter);
    app.command_key('a');
    app.type_text("9");
    app.press(Key::Enter);

    assert_eq!(maximum(&app), 9);
    assert!(ring_is_on(&app, BOX));
}

#[test]
fn a_refused_number_typed_after_enter_on_the_box_goes_back_when_enter_hands_the_keys_back() {
    let mut app = display_settings();
    move_the_ring_to(&mut app, SLIDER);
    for _ in 0..6 {
        app.press(Key::Right);
    }
    app.press(Key::Enter);
    app.command_key('a');
    app.type_text("11");

    app.press(Key::Enter);

    assert_eq!(maximum(&app), 10);
    assert_eq!(box_text(&app), "10");
    assert!(ring_is_on(&app, BOX));
}
