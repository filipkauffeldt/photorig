use rune::Key;

use super::*;
use crate::settings::{MultipleFolders, SortOrder};
use crate::state::{Overlay, SettingsTab};

fn open_settings() -> Harness {
    let mut app = synthetic(5);
    app.command_key(',');
    app
}

fn open_settings_on(tab: SettingsTab) -> Harness {
    let mut app = open_settings();
    app.click(tab.key());
    app
}

fn ring(app: &Harness) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.focused && element.focus_visible)
        .and_then(|element| element.key)
}

fn ring_is_on(app: &Harness, key: &str) -> bool {
    ring(app).as_deref() == Some(key)
}

fn press_all(app: &mut Harness, keys: &[Key]) {
    for key in keys {
        app.press(key.clone());
    }
}

fn space(app: &mut Harness) {
    app.type_text(" ");
}

fn rule_count(app: &Harness) -> usize {
    app.state().settings.caption_start.in_order().len()
}

#[test]
fn settings_open_with_no_ring_and_down_switches_tabs_with_the_ring_on() {
    let mut app = open_settings();
    assert_eq!(ring(&app), None);

    app.press(Key::Down);
    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::Display
    );
    assert!(ring_is_on(&app, "tab-display"));
    app.press(Key::Up);

    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::General
    );
    assert!(ring_is_on(&app, "tab-general"));
}

#[test]
fn right_enters_the_page_on_its_first_setting() {
    let mut app = open_settings();

    app.press(Key::Right);

    assert!(ring_is_on(&app, "auto-advance-switch"));
}

#[test]
fn up_and_down_go_between_rows_and_left_and_right_along_a_row() {
    let mut app = open_settings();

    press_all(&mut app, &[Key::Right, Key::Down, Key::Down]);
    assert!(ring_is_on(&app, "show-focus-point-switch"));
    app.press(Key::Up);
    assert!(ring_is_on(&app, "show-crop-switch"));
    press_all(&mut app, &[Key::Down, Key::Down]);
    assert!(ring_is_on(&app, "show-focus-peaking-switch"));
    app.press(Key::Down);
    let on_the_sort_row = ring(&app).unwrap_or_default();
    assert!(
        on_the_sort_row.starts_with("sort-choice-segment"),
        "{on_the_sort_row}"
    );
    app.press(Key::Right);

    let next_segment = ring(&app).unwrap_or_default();
    assert!(
        next_segment.starts_with("sort-choice-segment"),
        "{next_segment}"
    );
    assert_ne!(next_segment, on_the_sort_row);
}

#[test]
fn up_and_down_land_on_the_nearest_stop_when_rows_hold_different_numbers_of_stops() {
    let mut app = open_settings_on(SettingsTab::Metadata);
    for _ in 0..8 {
        if rule_count(&app) >= 1 {
            break;
        }
        app.click("caption-start-add");
        app.press(Key::Escape);
    }
    assert_eq!(rule_count(&app), 1);
    press_all(&mut app, &[Key::Right, Key::Down]);
    assert!(ring_is_on(&app, "caption-start-add"));

    app.press(Key::Down);
    assert!(ring_is_on(&app, "caption-rule-remove0"));
    press_all(&mut app, &[Key::Left, Key::Left]);
    assert!(ring_is_on(&app, "caption-rule-kind0-segment1"));
    app.press(Key::Up);

    assert!(ring_is_on(&app, "caption-start-add"));
}

#[test]
fn left_from_the_first_stop_of_a_row_goes_back_to_the_current_tab() {
    let mut app = open_settings_on(SettingsTab::Metadata);
    for _ in 0..8 {
        if rule_count(&app) >= 1 {
            break;
        }
        app.click("caption-start-add");
        app.press(Key::Escape);
    }
    assert_eq!(rule_count(&app), 1);
    press_all(&mut app, &[Key::Right, Key::Down, Key::Down]);
    press_all(&mut app, &[Key::Left, Key::Left, Key::Left]);
    assert!(ring_is_on(&app, "caption-rule-kind0-segment0"));

    app.press(Key::Left);

    assert!(ring_is_on(&app, "tab-metadata"));
    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::Metadata
    );
}

#[test]
fn enter_and_space_flip_a_switch() {
    let mut app = open_settings();
    let auto_advance = |app: &Harness| app.state().settings.general.auto_advance;
    let before = auto_advance(&app);
    app.press(Key::Right);

    space(&mut app);
    assert_eq!(auto_advance(&app), !before);
    app.press(Key::Enter);

    assert_eq!(auto_advance(&app), before);
    assert!(ring_is_on(&app, "auto-advance-switch"));
}

#[test]
fn enter_and_space_pick_a_segment_without_moving_picking_it() {
    let mut app = open_settings();
    let sort = |app: &Harness| app.state().settings.general.sort;
    press_all(
        &mut app,
        &[Key::Right, Key::Down, Key::Down, Key::Down, Key::Down],
    );
    for _ in 0..20 {
        if ring_is_on(&app, "sort-choice-segment0") {
            break;
        }
        app.press(Key::Left);
    }
    assert!(ring_is_on(&app, "sort-choice-segment0"));
    let before = sort(&app);

    app.press(Key::Right);
    assert_eq!(sort(&app), before);
    app.press(Key::Enter);
    assert_eq!(sort(&app), SortOrder::ALL[1]);
    app.press(Key::Right);
    space(&mut app);

    assert_eq!(sort(&app), SortOrder::ALL[2]);
}

#[test]
fn enter_and_space_press_a_button() {
    let mut app = open_settings_on(SettingsTab::Metadata);
    press_all(&mut app, &[Key::Right, Key::Down]);
    assert!(ring_is_on(&app, "caption-start-add"));
    let before = rule_count(&app);

    app.press(Key::Enter);
    assert_eq!(rule_count(&app), before + 1);
    app.press(Key::Escape);
    assert!(ring_is_on(&app, "caption-start-add"));
    space(&mut app);

    assert_eq!(rule_count(&app), before + 2);
}

#[test]
fn enter_opens_a_dropdown_that_keeps_its_own_keys() {
    let mut app = open_settings_on(SettingsTab::Display);
    let mode = |app: &Harness| app.state().settings.general.multiple_folders;
    let before = mode(&app);
    app.press(Key::Right);
    assert!(ring_is_on(&app, "multiple-folders-trigger"));

    app.press(Key::Enter);
    assert!(
        app.state()
            .overlay
            .settings_window()
            .unwrap()
            .multiple_folders_open
    );
    app.press(Key::Escape);
    assert!(
        !app.state()
            .overlay
            .settings_window()
            .unwrap()
            .multiple_folders_open
    );
    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    space(&mut app);
    let other = MultipleFolders::ALL
        .into_iter()
        .position(|candidate| candidate != before)
        .unwrap_or_default();
    let current = MultipleFolders::ALL
        .into_iter()
        .position(|candidate| candidate == before)
        .unwrap_or_default();
    let toward_the_other = match other > current {
        true => Key::Down,
        false => Key::Up,
    };
    app.press(toward_the_other);
    app.press(Key::Enter);

    assert_ne!(mode(&app), before);
    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
}

#[test]
fn enter_starts_typing_in_a_field_and_enter_or_escape_hands_the_keys_back() {
    let mut app = open_settings_on(SettingsTab::Editor);
    app.press(Key::Right);
    assert!(ring_is_on(&app, "editor-command"));

    app.press(Key::Enter);
    app.type_text("gimp");
    app.press(Key::Left);
    app.type_text("x");
    assert_eq!(
        app.state()
            .overlay
            .settings_window()
            .unwrap()
            .editor_command
            .text,
        "gimxp"
    );
    app.press(Key::Enter);
    assert!(ring_is_on(&app, "editor-command"));
    app.press(Key::Enter);
    app.type_text("y");
    app.press(Key::Escape);

    assert!(ring_is_on(&app, "editor-command"));
    assert_eq!(
        app.state()
            .overlay
            .settings_window()
            .unwrap()
            .editor_command
            .text,
        "gimxyp"
    );
    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    app.press(Key::Down);
    assert!(ring_is_on(&app, "editor-arguments"));
}

#[test]
fn escape_closes_settings_when_no_field_is_being_typed_in() {
    let mut app = open_settings();
    press_all(&mut app, &[Key::Right, Key::Down]);

    app.press(Key::Escape);

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn a_click_hides_the_ring_and_leaves_the_keys_where_they_were() {
    let mut app = open_settings();
    press_all(&mut app, &[Key::Right, Key::Down]);
    assert!(ring_is_on(&app, "show-crop-switch"));

    app.click("copy-diagnostics");
    assert_eq!(ring(&app), None);
    app.press(Key::Down);

    assert!(ring_is_on(&app, "show-focus-point-switch"));
}

#[test]
fn removing_a_caption_rule_with_enter_on_its_remove_button_keeps_the_keys_nearby() {
    let mut app = open_settings_on(SettingsTab::Metadata);
    for _ in 0..8 {
        if rule_count(&app) >= 2 {
            break;
        }
        app.click("caption-start-add");
        app.press(Key::Escape);
    }
    assert_eq!(rule_count(&app), 2);
    press_all(&mut app, &[Key::Right, Key::Down, Key::Down]);
    assert!(ring_is_on(&app, "caption-rule-remove0"));

    app.press(Key::Enter);
    assert_eq!(rule_count(&app), 1);
    assert!(ring_is_on(&app, "caption-rule-remove0"));
    app.press(Key::Enter);

    assert_eq!(rule_count(&app), 0);
    let landed = ring(&app).unwrap_or_default();
    assert!(
        ["caption-start-add", "code-file-add"].contains(&landed.as_str()),
        "{landed}"
    );
}

#[test]
fn an_application_chosen_after_settings_closed_is_still_saved() {
    let mut app = synthetic(3);
    app.command_key(',');
    app.click("tab-editor");
    app.click("editor-browse");
    app.click("close-settings");

    app.runtime
        .resolve_file_dialog(Some("/usr/bin/gimp".into()))
        .unwrap();
    app.settle();

    assert!(app.saved_settings().contains("/usr/bin/gimp"));
}
