use rune::{Key, Tx};

use super::metadata::{captioned_folder, saved};
use super::spelling::{marks_every_word, type_into};
use super::*;
use crate::metadata::Field;

const CAPTION: &str = "{seqn} wrnog goal";
const BESIDE_THE_MENU: f32 = 120.0;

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

// An installed dictionary puts its corrections first, so the items are found by name.
fn arrow_down_to(app: &mut Harness, item: &str) {
    let key = format!("field-menu-item-{item}");
    for _ in 0..20 {
        app.press(Key::Down);
        let highlighted = (app.runtime.elements().iter())
            .any(|element| element.focused && element.key.as_deref() == Some(key.as_str()));
        if highlighted {
            return;
        }
    }
    panic!("no {item} in the menu");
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

    arrow_down_to(&mut app, "add-word:wrnog");
    app.press(Key::Enter);

    assert_eq!(rune::spell::thread_learn_count(), learned_before + 1);
    assert!(app.state().settings.general.check_spelling);
    assert!(!is_open(&app));
    assert_eq!(caption(&app), CAPTION);
    app.type_text("fine");
    assert_eq!(caption(&app), "{seqn} fine goal");
}

#[test]
fn an_item_picked_with_the_keyboard_edits_the_field() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = with_a_caption_menu_open();

    arrow_down_to(&mut app, "cut");
    app.press(Key::Enter);

    assert_eq!(caption(&app), "{seqn}  goal");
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

#[derive(Debug, Clone, Copy)]
enum LeftBy {
    ClickingAnotherPhoto,
    ClickingAnotherField,
    TheWindowLosingFocus,
    ClosingTheWindow,
    TheAppMovingToAnotherPhoto,
    RefreshingTheFolder,
}

fn leave_the_menu(app: &mut Harness, way: LeftBy) {
    match way {
        // The first click only closes the menu.
        LeftBy::ClickingAnotherPhoto => (0..2).for_each(|_| app.click("c2")),
        LeftBy::ClickingAnotherField => {
            let (x, y) = app.position("field-headline");
            // Right of the middle, where the drawn menu does not cover the box.
            (0..2).for_each(|_| app.click_at((x + BESIDE_THE_MENU, y)));
        }
        LeftBy::TheWindowLosingFocus => {
            app.runtime.window_focus(false);
            app.settle();
            app.runtime.window_focus(true);
            app.settle();
            assert!(!is_open(app));
            app.click("c2");
        }
        LeftBy::ClosingTheWindow => app.runtime.update(|state, _| {
            state.ask_before_closing();
        }),
        LeftBy::TheAppMovingToAnotherPhoto => {
            app.runtime
                .update(|state, _| state.move_cursor(2, &mut Tx::default()));
            app.settle();
            app.press(Key::Escape);
        }
        LeftBy::RefreshingTheFolder => app.runtime.update(|state, _| state.refresh_folder()),
    }
}

#[test]
fn text_typed_before_the_menu_opened_is_saved_to_its_photo_however_the_menu_is_left() {
    use LeftBy::*;
    for way in [
        ClickingAnotherPhoto,
        ClickingAnotherField,
        TheWindowLosingFocus,
        ClosingTheWindow,
        TheAppMovingToAnotherPhoto,
        RefreshingTheFolder,
    ] {
        for field in [Field::Description, Field::Keywords] {
            let folder = captioned_folder(&[("a.jpg", "kept")]);
            let mut app = open(&folder);
            app.runtime.set_in_window_popup_menus(true);
            app.command_key('i');
            app.click(&format!("field-{}", field.as_key()));
            app.command_key('a');
            app.type_text("typed");
            app.press(Key::ContextMenu);
            assert!(is_open(&app));

            leave_the_menu(&mut app, way);

            let fields = saved(&mut app, &folder, "b.jpg").fields;
            match field {
                Field::Keywords => assert_eq!(fields.keywords, ["typed"], "{way:?}"),
                _ => assert_eq!(fields.description.as_deref(), Some("typed"), "{way:?}"),
            }
            let other = saved(&mut app, &folder, "a.jpg").fields;
            assert_eq!(other.description.as_deref(), Some("kept"), "{way:?}");
            assert!(other.keywords.is_empty(), "{way:?}");
        }
    }
}

#[test]
fn a_keyword_typed_in_the_template_editor_is_added_once_the_box_is_left() {
    for way in [LeftBy::ClickingAnotherField, LeftBy::TheWindowLosingFocus] {
        let mut app = drawing_menus();
        app.command_key('t');
        app.click("template-new");
        type_into(&mut app, "value-keywords", "typed");
        app.press(Key::ContextMenu);

        match way {
            LeftBy::TheWindowLosingFocus => {
                app.runtime.window_focus(false);
                app.settle();
                app.runtime.window_focus(true);
                app.settle();
                app.click("value-headline");
            }
            _ => (0..2).for_each(|_| app.click("value-headline")),
        }

        let draft = app.runtime.state.template_draft_mut().unwrap();
        assert_eq!(draft.row(Field::Keywords).items, ["typed"], "{way:?}");
    }
}
