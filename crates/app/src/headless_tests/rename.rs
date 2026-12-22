use photorig_core::Action;

use super::code_viewer::load_code_files;
use super::*;
use crate::state::Overlay;

fn rename_template_text(app: &mut Harness) -> Option<String> {
    let mut text = None;
    app.runtime.update(|state, _| {
        text = state
            .rename_template_mut()
            .map(|template| template.text.clone());
    });
    text
}

fn open_rename_on_the_first_photo(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.select(0);
        state.apply(Action::RenameSelection, transaction);
    });
    app.settle();
}

fn focus_the_template_by_clicking(app: &mut Harness) {
    app.click("rename-template");
}

fn typed(character: &str) -> KeyEvent {
    KeyEvent {
        key: Key::Text(character.to_owned()),
        mods: Mods::default(),
    }
}

fn pressed(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::default(),
    }
}

#[test]
fn escape_then_a_typed_character_in_the_same_frame_leaves_the_rename_text_untouched() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    open_rename_on_the_first_photo(&mut app);
    focus_the_template_by_clicking(&mut app);
    app.press(Key::Text("q".into()));

    app.runtime.key(pressed(Key::Escape));
    app.runtime.key(typed("x"));
    app.settle();

    assert!(matches!(app.state().overlay.top, Overlay::Rename(_)));
    assert_eq!(rename_template_text(&mut app), Some("aq".to_owned()));
}

#[test]
fn a_character_typed_in_the_same_frame_as_the_rename_applies_leaves_no_trace_of_the_dialog() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    open_rename_on_the_first_photo(&mut app);
    focus_the_template_by_clicking(&mut app);
    app.press(Key::Text("q".into()));

    app.runtime.key(pressed(Key::Enter));
    app.runtime.key(typed("x"));
    app.wait_for_the_file_operation();

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(rename_template_text(&mut app), None);
    assert!(folder.path().join("aq.jpg").exists());

    app.runtime.update(|state, transaction| {
        state.apply(Action::RenameSelection, transaction);
    });
    app.settle();
    assert_eq!(rename_template_text(&mut app), Some("aq".to_owned()));
}

#[test]
fn a_hot_code_names_the_files_and_its_value_cannot_leave_their_folder() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    let _codes = load_code_files(
        &mut app,
        &[("codes.txt", "//##\tdesk\taway\n//??\tsport\t../elsewhere")],
    );
    let rename_to = |app: &mut Harness, template: &str| {
        open_rename_on_the_first_photo(app);
        app.runtime
            .state
            .rename_template_mut()
            .unwrap()
            .replace_text(template);
        app.runtime.update(|state, _| state.apply_rename());
        app.wait_for_the_file_operation();
    };

    rename_to(&mut app, "[away]");
    assert!(folder.path().join("a.jpg").exists());
    rename_to(&mut app, "[desk]_{seqn}");

    assert!(folder.path().join("sport_1.jpg").exists());
}
