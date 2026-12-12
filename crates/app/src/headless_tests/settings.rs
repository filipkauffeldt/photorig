use photorig_core::Action;
use rune::{Chord, Key};

use super::*;
use crate::settings::{PairFile, SortOrder};
use crate::state::{Capture, Overlay, SettingsTab};

fn open_keyboard_tab(app: &mut Harness) {
    app.command_key(',');
    app.click("tab-keyboard");
}

fn narrow_the_list_to(app: &mut Harness, name: &str) {
    app.click("action-search");
    app.type_text(name);
}

#[test]
fn settings_open_from_the_shortcut_and_the_sidebar_and_close_on_escape() {
    let mut app = synthetic(5);

    app.command_key(',');
    assert!(app.shows("settings"));
    app.press(Key::Escape);
    assert!(!app.shows("settings"));
    app.click("nav-settings");
    app.click("close-settings");

    assert_eq!(app.state().overlay, Overlay::None);
}

#[test]
fn the_action_list_stays_inside_the_dialog_and_scrolls() {
    let mut app = synthetic(5);
    open_keyboard_tab(&mut app);
    let rect = |app: &Harness, key: &str| {
        app.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };

    let [_, dialog_top, _, dialog_height] = rect(&app, "settings");
    let [left, list_top, width, list_height] = rect(&app, "bindings");
    assert!(list_top + list_height <= dialog_top + dialog_height);
    let row_before = app.position("row-NextImage");
    app.runtime.wheel_xy(
        left + width / 2.0,
        list_top + list_height / 2.0,
        0.0,
        -300.0,
    );
    app.settle();

    assert!(app.position("row-NextImage").1 < row_before.1);
}

#[test]
fn rebinding_a_key_applies_at_once_and_is_saved() {
    let mut app = synthetic(5);
    open_keyboard_tab(&mut app);
    narrow_the_list_to(&mut app, "Tag");

    app.click("bind-ToggleTag");
    app.type_text("j");
    app.click("close-settings");
    app.type_text("t");
    assert!(!app.state().records[0].tagged);
    app.type_text("j");

    assert!(app.state().records[0].tagged);
    let saved = std::fs::read_to_string(app.config_file("keymap.toml")).unwrap();
    assert!(saved.contains("toggle_tag = [\"j\"]"), "{saved}");
    let config = app.config;
    let mut reopened = synthetic_with_config(5, config);
    reopened.type_text("j");
    assert!(reopened.state().records[0].tagged);
}

#[test]
fn a_taken_chord_warns_and_can_be_replaced() {
    let mut app = synthetic(5);
    open_keyboard_tab(&mut app);
    narrow_the_list_to(&mut app, "5 stars");

    app.click("bind-Rate5");
    app.type_text("t");

    assert!(app.shows("conflict") && app.shows_text("Tag"));
    assert!(matches!(
        app.state().settings_window.capture,
        Capture::Conflict {
            holder: Action::ToggleTag,
            ..
        }
    ));
    app.click("replace-binding");
    app.click("close-settings");
    app.type_text("t");
    assert_eq!(app.state().records[0].rating.0, 5);
    assert!(!app.state().records[0].tagged);
}

#[test]
fn escape_cancels_recording_and_reset_restores_the_defaults() {
    let mut app = synthetic(5);
    open_keyboard_tab(&mut app);
    narrow_the_list_to(&mut app, "Tag");
    app.click("bind-ToggleTag");

    app.press(Key::Escape);
    assert_eq!(app.state().settings_window.capture, Capture::Idle);
    assert!(app.shows("settings"));
    app.click("bind-ToggleTag");
    app.command_key('j');
    assert_eq!(
        app.state()
            .keys
            .label(Action::ToggleTag)
            .as_deref()
            .map(|label| label.ends_with('J')),
        Some(true)
    );
    app.click("reset-keymap");
    app.click("close-settings");
    app.type_text("t");

    assert!(app.state().records[0].tagged);
}

#[test]
fn edits_to_the_keymap_file_apply_while_the_app_runs() {
    let mut app = synthetic(5);

    std::fs::write(
        app.config_file("keymap.toml"),
        "[actions]\ntoggle_tag = [\"j\"]\n",
    )
    .unwrap();
    app.wait_until("the keymap to reload", |state| {
        state.keys.action_with(Chord::parse("j").unwrap()) == Some(Action::ToggleTag)
    });
    app.type_text("j");

    assert!(app.state().records[0].tagged);
}

#[test]
fn the_keyboard_tab_names_a_default_that_lost_its_key() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("keymap.toml"),
        "[actions]\nrate5 = [\"mod+g\"]\n",
    )
    .unwrap();
    let mut app = synthetic_with_config(5, config);

    open_keyboard_tab(&mut app);

    assert!(app.shows("keymap-notes"));
    assert!(app.shows_text(&format!(
        "Ingest has no key: {} is used by 5 stars",
        Chord::parse("mod+g").unwrap().label()
    )));
}

#[test]
fn general_settings_change_auto_advance_and_sort() {
    let mut app = synthetic(5);
    app.command_key(',');

    app.click("auto-advance-switch");
    app.click_text("Filename");

    assert!(app.state().settings.general.auto_advance);
    assert_eq!(app.state().settings.general.sort, SortOrder::Filename);
}

#[test]
fn editor_settings_are_typed_saved_and_read_back() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-editor");

    app.click("editor-command");
    app.type_text("darktable");
    app.click_text("JPEG");

    let config = app.config;
    let reopened = launch_with_config(Options::default(), config);
    assert_eq!(reopened.state().settings.editor.command, "darktable");
    assert_eq!(reopened.state().settings.editor.send, PairFile::Jpeg);
    assert_eq!(reopened.state().settings.editor.arguments, "{files}");
}

#[test]
fn a_long_editor_path_keeps_browse_inside_the_window() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-editor");

    app.click("editor-command");
    app.type_text(r"C:\Program Files\Adobe\Adobe Photoshop 2027\Photoshop.exe");
    app.settle();

    let window = rect_of(&app, "settings");
    let browse = rect_of(&app, "editor-browse");
    assert!(
        browse[0] + browse[2] <= window[0] + window[2],
        "browse {browse:?} spills out of {window:?}"
    );
}

#[test]
fn the_keymap_editor_shortcut_opens_the_keyboard_tab() {
    let mut app = synthetic(5);

    app.runtime.update(|state, transaction| {
        state.apply(Action::OpenKeymapEditor, transaction);
    });
    app.settle();

    assert_eq!(app.state().settings_window.tab, SettingsTab::Keyboard);
}
