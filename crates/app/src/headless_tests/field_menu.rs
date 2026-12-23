use rune::Key;

use super::spelling::{marks_every_word, type_into};
use super::*;
use crate::metadata::Field;

const CAPTION: &str = "{seqn} wrnog goal";

fn drawing_menus() -> Harness {
    let mut app = synthetic(2);
    app.runtime.set_in_window_popup_menus(true);
    app
}

fn with_a_caption_menu_open() -> Harness {
    let mut app = drawing_menus();
    app.click("field-description");
    app.command_key('a');
    app.type_text(CAPTION);
    app.runtime.update(|state, _| {
        let text = &mut state.inspector.editor_mut(Field::Description).text;
        let start = text.text.find("wrnog").unwrap();
        text.set_selection(start, start + "wrnog".len());
    });
    app.settle();
    app.press(Key::ContextMenu);
    app
}

fn draws(app: &Harness, item: &str) -> bool {
    let key = format!("field-menu-item-{item}");
    (app.runtime.elements().iter()).any(|element| element.key.as_deref() == Some(key.as_str()))
}

fn is_open(app: &Harness) -> bool {
    app.state().menus.field_menu().is_some()
}

fn caption(app: &Harness) -> &str {
    &app.state().inspector.editor(Field::Description).text.text
}

#[test]
fn escape_leaves_the_caption_as_typed_with_its_selection_and_focus() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = with_a_caption_menu_open();
    assert!(draws(&app, "add-word:wrnog"));

    app.press(Key::Escape);

    assert!(!is_open(&app));
    assert_eq!(caption(&app), CAPTION);
    assert_eq!(app.state().focused_field(), Some(Field::Description));
    app.type_text("fine");
    assert_eq!(caption(&app), "{seqn} fine goal");
}

#[test]
fn arrows_and_enter_add_the_word_and_give_the_field_back() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = with_a_caption_menu_open();
    let learned_before = rune::spell::thread_learn_count();

    app.press(Key::Down);
    app.press(Key::Enter);

    assert_eq!(rune::spell::thread_learn_count(), learned_before + 1);
    assert!(app.state().settings.general.check_spelling);
    assert!(!is_open(&app));
    assert_eq!(caption(&app), CAPTION);
    app.type_text("fine");
    assert_eq!(caption(&app), "{seqn} fine goal");
}

#[test]
fn a_clicked_item_edits_the_field_it_was_opened_on() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = with_a_caption_menu_open();

    app.click("field-menu-item-cut");

    assert_eq!(caption(&app), "{seqn}  goal");
}

#[test]
fn a_field_without_spelling_gets_the_editing_items_only() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = drawing_menus();
    type_into(&mut app, "field-keywords", "wrnog");

    app.press(Key::ContextMenu);

    assert!(draws(&app, "paste"));
    assert!(!draws(&app, "spellcheck"));
    app.press(Key::Escape);
    let keywords = &app.state().inspector.editor(Field::Keywords).text.text;
    assert_eq!(keywords, "wrnog");
}

#[test]
fn enter_straight_after_opening_leaves_checking_on() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = with_a_caption_menu_open();

    app.press(Key::Enter);

    assert!(app.state().settings.general.check_spelling);
}

#[test]
fn a_menu_in_the_template_editor_closes_alone_and_leaves_the_typed_text() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    for field in [Field::Headline, Field::Keywords] {
        let mut app = drawing_menus();
        app.command_key('t');
        app.click("template-new");
        type_into(&mut app, &format!("value-{}", field.as_key()), "wrnog");
        app.press(Key::ContextMenu);
        assert!(is_open(&app));

        app.press(Key::Escape);

        assert!(!is_open(&app));
        app.type_text(" goal");
        let draft = app.runtime.state.template_draft_mut().unwrap();
        assert_eq!(draft.row(field).input.text, "wrnog goal", "{field:?}");
    }
}
