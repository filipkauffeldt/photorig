use rune::{Key, PopupEntry};

use super::*;
use crate::metadata::Field;
use crate::state::SettingsTab;

const CAPTION: &str = "goal {seqn} =ab= [player] wrnog";
const HOT_CODES: &str = "//##\tplayer\nbackup\tSam Spare\nln\tLinus Nordqvist\n";

pub(super) fn marks_every_word(text: &str) -> Vec<(usize, usize)> {
    text.split(|character: char| !character.is_alphabetic())
        .filter(|word| word.len() > 1)
        .map(|word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            (start, start + word.len())
        })
        .collect()
}

fn captioning() -> Harness {
    let mut app = synthetic(2);
    let codes = app.config.path().join("codes.txt");
    std::fs::write(&codes, HOT_CODES).unwrap();
    app.runtime.update(|state, _| {
        state.settings.code_replacement_files = vec![codes];
        state.save_settings();
    });
    restart_synthetic(app)
}

fn restart_synthetic(mut app: Harness) -> Harness {
    app.runtime.state.save_before_closing();
    let Harness { runtime, config } = app;
    drop(runtime);
    synthetic_with_config(2, config)
}

pub(super) fn type_into(app: &mut Harness, key: &str, typed: &str) {
    app.click(key);
    app.type_text(typed);
}

fn open_menu_at(app: &mut Harness, field: Field, word: &str) -> Vec<String> {
    app.runtime.update(|state, _| {
        let text = &mut state.inspector.editor_mut(field).text;
        let start = text.text.find(word).unwrap();
        text.set_selection(start, start + word.len());
    });
    app.settle();
    menu_of_the_focused_field(app)
}

fn menu_of_the_focused_field(app: &mut Harness) -> Vec<String> {
    app.press(Key::ContextMenu);
    let ids = app.runtime.popup_menu().map_or_else(Vec::new, |menu| {
        (menu.entries().iter())
            .filter_map(|entry| match entry {
                PopupEntry::Item(item) => Some(item.id().to_owned()),
                _ => None,
            })
            .collect()
    });
    let _ = app.runtime.resolve_popup(None);
    app.settle();
    ids
}

fn offers(menu: &[String], id: &str) -> bool {
    menu.iter().any(|offered| offered == id)
}

#[test]
fn a_misspelled_caption_word_can_be_added_but_our_syntax_is_not_marked() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = captioning();
    type_into(&mut app, "field-description", CAPTION);

    for (word, marked) in [
        ("wrnog", true),
        ("seqn", false),
        ("ab", false),
        ("player", false),
    ] {
        let menu = open_menu_at(&mut app, Field::Description, word);

        assert_eq!(offers(&menu, &format!("add-word:{word}")), marked, "{word}");
    }
}

#[test]
fn names_in_the_loaded_code_lists_are_not_marked() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = captioning();
    app.click("field-description");
    app.command_key('a');
    for character in "=ln= passes Spare's wrnog".chars() {
        app.type_text(&character.to_string());
    }

    let text = app
        .state()
        .inspector
        .editor(Field::Description)
        .text
        .text
        .clone();
    assert_eq!(text, "Linus Nordqvist passes Spare's wrnog");
    for (word, marked) in [
        ("Linus", false),
        ("Nordqvist", false),
        ("Spare", false),
        ("passes", true),
        ("wrnog", true),
    ] {
        let menu = open_menu_at(&mut app, Field::Description, word);

        assert_eq!(offers(&menu, &format!("add-word:{word}")), marked, "{word}");
    }
}

#[test]
fn prose_fields_check_spelling_and_the_others_do_not() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = synthetic(2);

    for (field, checked) in [
        (Field::Headline, true),
        (Field::Title, true),
        (Field::Keywords, false),
    ] {
        type_into(&mut app, &format!("field-{}", field.as_key()), "wrnog");

        let menu = menu_of_the_focused_field(&mut app);

        assert_eq!(offers(&menu, "spellcheck"), checked, "{field:?}");
    }
    app.press(Key::Escape);
    app.command_key('t');
    app.click("template-new");
    type_into(&mut app, "value-headline", "wrnog");

    assert!(offers(&menu_of_the_focused_field(&mut app), "spellcheck"));
}

#[test]
fn the_settings_switch_turns_checking_off_and_stays_off_after_a_restart() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = synthetic(2);
    app.runtime
        .update(|state, _| state.open_settings(SettingsTab::General));
    app.settle();

    let warns = app
        .runtime
        .elements()
        .iter()
        .any(|element| element.key.as_deref() == Some("no-dictionary"));
    assert_eq!(
        warns,
        cfg!(target_os = "linux") && rune::spell::available_languages().is_empty()
    );
    app.click("check-spelling-switch");
    let mut app = restart_synthetic(app);
    type_into(&mut app, "field-description", "wrnog");
    let menu = open_menu_at(&mut app, Field::Description, "wrnog");

    assert!(!app.state().settings.general.check_spelling);
    assert!(offers(&menu, "spellcheck"));
    assert!(!offers(&menu, "add-word:wrnog"));
}

#[test]
fn added_words_and_chosen_languages_are_kept_and_given_to_the_checker_again() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let mut app = synthetic(2);
    type_into(&mut app, "field-description", "wrnog");
    app.runtime.set_in_window_popup_menus(true);
    open_menu_at(&mut app, Field::Description, "wrnog");
    app.press(Key::ContextMenu);
    app.click("field-menu-item-add-word:wrnog");
    app.runtime
        .update(|state, _| state.keep_spelling_languages(vec!["sv-SE".into()]));
    let learned_before = rune::spell::thread_learn_count();

    let app = restart_synthetic(app);

    let saved: &[&str] = if cfg!(target_os = "linux") {
        &["wrnog"]
    } else {
        &[]
    };
    assert_eq!(app.state().settings.general.added_words, saved);
    assert_eq!(app.state().settings.general.spelling_languages, ["sv-SE"]);
    let handed_over = rune::spell::thread_learn_count() - learned_before;
    assert_eq!(handed_over, u64::from(cfg!(target_os = "linux")));
}

#[test]
fn spelling_settings_survive_moving_the_app_state_out_of_the_settings_file() {
    let _checker = rune::spell::with_test_misspelled(marks_every_word);
    let config = tempfile::tempdir().unwrap();
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let settings = config.path().join("settings.toml");
    let before_the_move = format!(
        "recent_folders = [{:?}]\n\
         [general]\n\
         check_spelling = false\n\
         spelling_languages = [\"sv-SE\"]\n\
         added_words = [\"wrnog\"]\n",
        folder.path()
    );
    std::fs::write(&settings, before_the_move).unwrap();
    let mut app = synthetic_with_config(2, config);
    app.runtime.update(|state, _| state.toggle_auto_advance());

    let app = restart_synthetic(app);

    let general = &app.state().settings.general;
    assert!(!general.check_spelling);
    assert_eq!(general.spelling_languages, ["sv-SE"]);
    assert_eq!(general.added_words, ["wrnog"]);
    let written = std::fs::read_to_string(settings).unwrap();
    assert!(!written.contains("recent_folders"), "{written}");
}
