use std::sync::Arc;

use photorig_core::Action;
use rune::{Chord, Key, Mods};
use tempfile::TempDir;

use super::*;
use crate::metadata::Field;
use crate::state::{Overlay, code_cell_key, code_row_key};

const CODES: &str = "fce\tFC Example\tFCE\n\
                     jd\tJane Doe (23)\tDoe\tJane Doe\n\
                     stv\tStora Valla\n";

fn open_chord() -> Mods {
    Mods {
        ctrl: true,
        shift: true,
        ..Mods::default()
    }
}

fn show_codes(app: &mut Harness) {
    app.key_with(Key::Text(" ".into()), open_chord());
}

fn selected_cell(app: &Harness) -> Option<(usize, usize)> {
    app.state()
        .overlay
        .code_viewer()
        .map(|viewer| (viewer.row, viewer.column))
}

pub(super) fn load_code_files(app: &mut Harness, files: &[(&str, &str)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let paths = files
        .iter()
        .map(|(name, text)| {
            let path = folder.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        })
        .collect();
    app.runtime.state.settings.code_replacement_files = paths;
    app.runtime.state.apply_metadata_settings();
    folder
}

fn app_with_codes() -> (Harness, TempDir) {
    let mut app = synthetic(5);
    let folder = load_code_files(&mut app, &[("codes.txt", CODES)]);
    (app, folder)
}

fn caption(app: &Harness) -> String {
    app.state()
        .inspector
        .editor(Field::Description)
        .text
        .text
        .clone()
}

fn start_typing_a_caption(app: &mut Harness, text: &str) {
    app.command_key('i');
    app.runtime
        .state
        .inspector
        .editor_mut(Field::Description)
        .text
        .replace_text(text);
    app.type_text("");
}

fn put_the_caret_at(app: &mut Harness, start: usize, end: usize) {
    let text = &mut app
        .runtime
        .state
        .inspector
        .editor_mut(Field::Description)
        .text;
    text.set_selection(start, end);
}

fn clipboard_text(app: &Harness) -> Option<String> {
    let request = app.runtime.copy_request.as_ref()?;
    Some(request.content().text().to_owned())
}

#[test]
fn the_shortcut_opens_the_window_and_escape_closes_it() {
    let (mut app, _files) = app_with_codes();

    show_codes(&mut app);
    assert!(matches!(app.state().overlay.top, Overlay::CodeViewer(_)));
    assert!(app.shows("code-sheet"));
    app.press(Key::Escape);

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn a_reopened_codes_window_starts_from_an_empty_search() {
    let (mut app, _files) = app_with_codes();

    show_codes(&mut app);
    app.type_text("jan");

    app.press(Key::Escape);

    assert!(app.state().overlay.code_viewer().is_none());

    show_codes(&mut app);

    let viewer = app.state().overlay.code_viewer().unwrap();
    assert_eq!(viewer.search.text, "");
    assert_eq!((viewer.row, viewer.column), (0, 1));
}

#[test]
fn nothing_on_screen_is_a_button_for_it() {
    let (mut app, _files) = app_with_codes();
    let buttons_about_codes = |app: &Harness| {
        app.runtime
            .elements()
            .into_iter()
            .filter(|element| element.role == "button")
            .filter(|element| {
                let named = element.label.clone().or(element.text.clone());
                named.is_some_and(|name| name.to_lowercase().contains("code"))
            })
            .count()
    };

    let before = buttons_about_codes(&app);
    show_codes(&mut app);
    app.press(Key::Escape);
    app.command_key(',');
    let in_settings = buttons_about_codes(&app);

    assert_eq!((before, in_settings), (0, 0));
}

#[test]
fn it_has_one_column_per_variation_of_the_widest_row_and_empty_cells_stay_empty() {
    let (mut app, _files) = app_with_codes();

    show_codes(&mut app);

    assert!(app.shows_text("#3") && !app.shows_text("#4"));
    assert!(app.shows("code-cell-0-3") && !app.shows("code-cell-0-4"));
    assert!(app.shows_text("=fce=") && app.shows_text("=jd="));
    let shown = app.state().code_sections_shown().unwrap();
    assert_eq!(shown.sections[0].rows[0].cell(3), None);
}

#[test]
fn the_filtered_sections_are_reused_until_the_search_or_the_code_files_change() {
    let (mut app, _files) = app_with_codes();
    show_codes(&mut app);
    let first = app.state().code_sections_shown().unwrap();

    app.settle();
    let unchanged = app.state().code_sections_shown().unwrap();
    app.type_text("doe");
    let searched = app.state().code_sections_shown().unwrap();
    app.runtime.state.settings.code_replacement_files.clear();
    app.runtime.state.apply_metadata_settings();
    let without_files = app.state().code_sections_shown().unwrap();

    assert!(Arc::ptr_eq(&first, &unchanged));
    assert!(!Arc::ptr_eq(&unchanged, &searched));
    assert_eq!(searched.sections[0].rows.len(), 1);
    assert!(without_files.sections.is_empty());
}

#[test]
fn each_file_has_a_section_with_its_name_count_and_delimiter() {
    let mut app = synthetic(5);
    let _files = load_code_files(
        &mut app,
        &[("teams.txt", "dif\tDegerfors IF\n"), ("people.txt", CODES)],
    );

    show_codes(&mut app);

    assert!(app.shows_text("teams.txt"));
    assert!(app.shows_text("· 1 code · delimiter ="));
    assert!(app.shows_text("people.txt"));
    assert!(app.shows_text("· 3 codes · delimiter ="));
}

#[test]
fn typing_filters_the_rows_by_code_or_any_cell_ignoring_case() {
    let (mut app, _files) = app_with_codes();
    show_codes(&mut app);

    app.type_text("DOE");

    assert!(app.shows("code-row-0") && !app.shows("code-row-1"));
    assert!(app.shows_text("=jd="));
    assert!(app.shows_text("· 1 of 3 codes · delimiter ="));
    app.runtime
        .update(|state, _| state.code_search_mut().unwrap().replace_text(""));
    app.type_text("stv");
    assert!(app.shows_text("=stv=") && !app.shows_text("=fce="));
}

#[test]
fn the_selection_starts_on_the_first_rows_first_variation() {
    let (mut app, _files) = app_with_codes();

    show_codes(&mut app);

    assert_eq!(selected_cell(&app), Some((0, 1)));
}

#[test]
fn the_arrows_move_the_cell_while_the_search_keeps_the_text_focus() {
    let (mut app, _files) = app_with_codes();
    show_codes(&mut app);

    app.press(Key::Right);
    assert_eq!(selected_cell(&app), Some((0, 2)));
    app.press(Key::Down);
    app.press(Key::Right);
    assert_eq!(selected_cell(&app), Some((1, 3)));
    app.press(Key::Down);
    assert_eq!(selected_cell(&app), Some((2, 3)));
    app.press(Key::Down);
    assert_eq!(selected_cell(&app), Some((2, 3)));
    app.press(Key::Left);
    app.press(Key::Left);
    app.press(Key::Left);
    assert_eq!(selected_cell(&app), Some((2, 0)));
    app.press(Key::Up);
    app.press(Key::Up);
    app.press(Key::Up);
    assert_eq!(selected_cell(&app), Some((0, 0)));
    app.type_text("j");
    assert_eq!(
        app.state().overlay.code_viewer().unwrap().search.text,
        "j".to_owned()
    );
}

#[test]
fn enter_pastes_the_selected_cell_into_the_caption_at_the_caret_and_closes() {
    let (mut app, _files) = app_with_codes();
    start_typing_a_caption(&mut app, "Hello world");
    put_the_caret_at(&mut app, 5, 5);

    show_codes(&mut app);
    app.press(Key::Right);
    app.press(Key::Enter);

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(caption(&app), "HelloFCE world");
    let editor = &app.state().inspector.editor(Field::Description).text;
    assert_eq!(editor.range(), (8, 8));
    assert_eq!(app.state().focused_field(), Some(Field::Description));
    assert_eq!(
        app.state().current_fields().unwrap().description.as_deref(),
        Some("HelloFCE world")
    );
}

#[test]
fn pasting_replaces_the_selected_text() {
    let (mut app, _files) = app_with_codes();
    start_typing_a_caption(&mut app, "Hello world");
    put_the_caret_at(&mut app, 6, 11);

    show_codes(&mut app);
    app.press(Key::Enter);

    assert_eq!(caption(&app), "Hello FC Example");
}

#[test]
fn a_double_click_on_a_cell_pastes_it_the_same_way() {
    let (mut app, _files) = app_with_codes();
    start_typing_a_caption(&mut app, "Hi ");
    put_the_caret_at(&mut app, 3, 3);
    show_codes(&mut app);

    app.click("code-cell-1-3");
    app.click("code-cell-1-3");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(caption(&app), "Hi Jane Doe");
}

#[test]
fn the_code_cell_pastes_the_first_variation() {
    let (mut app, _files) = app_with_codes();
    start_typing_a_caption(&mut app, "");
    show_codes(&mut app);
    app.press(Key::Left);

    app.press(Key::Enter);

    assert_eq!(caption(&app), "FC Example");
}

#[test]
fn an_empty_cell_pastes_nothing_and_leaves_the_window_open() {
    let (mut app, _files) = app_with_codes();
    start_typing_a_caption(&mut app, "x");
    show_codes(&mut app);
    app.press(Key::Right);
    app.press(Key::Right);

    app.press(Key::Enter);
    app.press(Key::Right);
    app.press(Key::Enter);

    assert!(matches!(app.state().overlay.top, Overlay::CodeViewer(_)));
    assert_eq!(caption(&app), "x");
}

#[test]
fn escape_closes_it_without_changing_the_field() {
    let (mut app, _files) = app_with_codes();
    start_typing_a_caption(&mut app, "Keep");

    show_codes(&mut app);
    app.press(Key::Escape);

    assert_eq!(caption(&app), "Keep");
    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn with_no_field_focused_the_cell_is_copied_to_the_clipboard() {
    let (mut app, _files) = app_with_codes();
    assert_eq!(app.state().focused_field(), None);

    show_codes(&mut app);
    app.press(Key::Enter);

    assert_eq!(clipboard_text(&app).as_deref(), Some("FC Example"));
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(app.shows_text("Copied"));
}

#[test]
fn a_double_click_copies_too_when_no_field_was_focused() {
    let (mut app, _files) = app_with_codes();
    show_codes(&mut app);

    app.click("code-cell-1-2");
    app.click("code-cell-1-2");

    assert_eq!(clipboard_text(&app).as_deref(), Some("Doe"));
}

#[test]
fn the_remapped_chord_opens_it_and_the_old_one_no_longer_does() {
    let (mut app, _files) = app_with_codes();
    let chord = Chord::parse("ctrl+shift+k").unwrap();
    app.runtime.state.keys = app
        .state()
        .keys
        .rebound(Action::ShowCodeReplacements, chord);

    show_codes(&mut app);
    assert!(matches!(app.state().overlay.top, Overlay::None));
    app.key_with(Key::Text("k".into()), open_chord());

    assert!(matches!(app.state().overlay.top, Overlay::CodeViewer(_)));
}

#[test]
fn without_code_files_it_only_says_so() {
    let mut app = synthetic(5);

    show_codes(&mut app);

    assert!(app.shows_text("No code replacement files"));
    assert!(!app.shows("code-search"));
    assert!(!app.shows("code-list"));
}

#[test]
fn the_shortcut_sheet_lists_it() {
    let mut app = synthetic(5);

    app.press(Key::Function(1));

    assert!(app.shows_text("Code replacements"));
}

const FOUR_VARIATIONS: &str = "jan7\tJan Example (7) of Degerfors IF\tExample of Degerfors\tJan Example the goalkeeper\tJ. Example at Stora Valla\n\
                               fcj\tFC Jankowo\tJankowo\n";

const SIX_VARIATIONS: &str =
    "jd\tJane Doe (23)\tDoe\tJane Doe\tJ. Doe\tJane D.\tThe sixth variation\n";

fn element(app: &Harness, key: &str) -> rune::ElementInfo {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"))
}

fn fully_visible(app: &Harness, key: &str) -> bool {
    let shown = element(app, key);
    let [x, y, width, height] = shown.rect;
    let [visible_x, visible_y, visible_width, visible_height] = shown.visible;
    (x - visible_x).abs() < 0.5
        && (y - visible_y).abs() < 0.5
        && (width - visible_width).abs() < 0.5
        && (height - visible_height).abs() < 0.5
}

fn right_edge(app: &Harness, key: &str) -> f32 {
    let [x, _, width, _] = element(app, key).visible;
    x + width
}

fn left_edge(app: &Harness, key: &str) -> f32 {
    element(app, key).visible[0]
}

#[test]
fn four_variations_fit_without_sideways_scroll_at_the_default_size() {
    let mut app = synthetic(5);
    let _files = load_code_files(&mut app, &[("codes.txt", FOUR_VARIATIONS)]);

    show_codes(&mut app);

    for column in 0..=4 {
        let key = code_cell_key(0, column);
        assert!(fully_visible(&app, &key), "{key} is cut off");
    }
    assert!(right_edge(&app, &code_cell_key(0, 4)) <= right_edge(&app, "code-list") + 0.5);
    assert!(app.shows_text("Jan Example (7) of Degerfors IF"));
}

#[test]
fn six_variations_scroll_and_right_to_the_sixth_brings_it_into_view() {
    let mut app = synthetic(5);
    let _files = load_code_files(&mut app, &[("codes.txt", SIX_VARIATIONS)]);
    show_codes(&mut app);
    assert!(!fully_visible(&app, &code_cell_key(0, 6)));

    for _ in 1..6 {
        app.press(Key::Right);
    }
    app.settle();

    assert_eq!(app.state().overlay.code_viewer().unwrap().column, 6);
    assert!(fully_visible(&app, &code_cell_key(0, 6)));
    assert!(fully_visible(&app, &code_cell_key(0, 0)));
    assert!(left_edge(&app, &code_cell_key(0, 6)) >= right_edge(&app, &code_cell_key(0, 0)) - 0.5);
}

#[test]
fn the_code_column_stays_pinned_and_left_brings_the_first_variation_back_beside_it() {
    let mut app = synthetic(5);
    let _files = load_code_files(&mut app, &[("codes.txt", SIX_VARIATIONS)]);
    show_codes(&mut app);
    for _ in 1..6 {
        app.press(Key::Right);
    }
    app.settle();

    for _ in 1..6 {
        app.press(Key::Left);
    }
    app.settle();

    assert_eq!(app.state().overlay.code_viewer().unwrap().column, 1);
    assert!(fully_visible(&app, &code_cell_key(0, 0)));
    assert!(left_edge(&app, &code_cell_key(0, 1)) >= right_edge(&app, &code_cell_key(0, 0)) - 0.5);
    assert!(fully_visible(&app, &code_cell_key(0, 1)));
}

#[test]
fn down_scrolls_the_list_to_keep_the_selected_row_in_view() {
    let mut app = synthetic(5);
    let many_codes: String = (0..60)
        .map(|number| format!("c{number}\tName {number}\n"))
        .collect();
    let _files = load_code_files(&mut app, &[("codes.txt", &many_codes)]);
    show_codes(&mut app);

    for _ in 0..59 {
        app.press(Key::Down);
    }
    app.settle();

    assert!(fully_visible(&app, &code_cell_key(59, 1)));
}

const LONG_TABLE: usize = 5_000;

fn app_with_a_long_table() -> (Harness, TempDir) {
    let mut app = synthetic(5);
    let long_table: String = (0..LONG_TABLE)
        .map(|number| format!("c{number}\tName {number}\tAlias {number}\n"))
        .collect();
    let folder = load_code_files(&mut app, &[("codes.txt", &long_table)]);
    show_codes(&mut app);
    (app, folder)
}

fn mounted_code_rows(app: &Harness) -> usize {
    (app.runtime.elements().iter())
        .filter(|element| {
            (element.key.as_deref()).is_some_and(|key| {
                key.strip_prefix("code-row-")
                    .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
            })
        })
        .count()
}

#[test]
fn thousands_of_codes_build_only_the_rows_in_view() {
    let (app, _files) = app_with_a_long_table();

    assert!(app.shows("code-row-0") && app.shows(&code_cell_key(0, 1)));
    assert!(!app.shows(&code_row_key(LONG_TABLE - 1)));
    assert!(mounted_code_rows(&app) < 60, "{}", mounted_code_rows(&app));
    assert!(app.shows("code-heading-0") && app.shows("code-titles-0"));
}

#[test]
fn the_arrows_reach_a_row_that_is_not_built_yet() {
    let (mut app, _files) = app_with_a_long_table();
    app.runtime.state.select_code_cell(LONG_TABLE - 10, 1);

    app.press(Key::Down);
    app.settle();

    assert_eq!(selected_cell(&app), Some((LONG_TABLE - 9, 1)));
    assert!(fully_visible(&app, &code_cell_key(LONG_TABLE - 9, 1)));
    assert!(!app.shows("code-row-0"));
}

#[test]
fn a_far_row_reached_sideways_keeps_the_code_column_pinned_beside_it() {
    let mut app = synthetic(5);
    let rows: String = (0..2_000)
        .map(|number| format!("c{number}\tOne\tTwo\tThree\tFour\tFive\tSix\n"))
        .collect();
    let _files = load_code_files(&mut app, &[("codes.txt", &rows)]);
    show_codes(&mut app);
    app.runtime.state.select_code_cell(1_500, 1);

    for _ in 0..5 {
        app.press(Key::Right);
    }
    app.settle();

    assert!(fully_visible(&app, &code_cell_key(1_500, 6)));
    assert!(fully_visible(&app, &code_cell_key(1_500, 0)));
}

#[test]
fn every_section_keeps_its_own_heading_and_titles_while_scrolling_through_a_long_one() {
    let mut app = synthetic(5);
    let long_table: String = (0..300)
        .map(|number| format!("a{number}\tName {number}\n"))
        .collect();
    let _files = load_code_files(
        &mut app,
        &[
            ("teams.txt", "dif\tDegerfors IF\n"),
            ("people.txt", &long_table),
        ],
    );
    show_codes(&mut app);

    app.runtime.state.select_code_cell(250, 1);
    app.press(Key::Down);
    app.settle();

    assert!(!app.shows("code-heading-0"));
    app.runtime.state.select_code_cell(1, 1);
    app.press(Key::Up);
    app.settle();
    assert!(app.shows("code-heading-0") && app.shows("code-titles-0"));
    assert!(app.shows_text("teams.txt") && app.shows_text("· 1 code · delimiter ="));
}

#[test]
fn the_code_column_fits_a_long_code_and_stays_narrow_for_short_ones() {
    let mut app = synthetic(5);
    let _files = load_code_files(
        &mut app,
        &[
            ("short.txt", "a\tApple\n"),
            ("long.txt", "degerfors-stora-valla\tStora Valla\n"),
        ],
    );

    show_codes(&mut app);

    let code_text = app
        .runtime
        .elements()
        .into_iter()
        .find(|element| element.text.as_deref() == Some("=degerfors-stora-valla="))
        .expect("the long code is shown");
    assert!(!code_text.text_cut, "the long code is cut");
    let short_column = element(&app, &code_cell_key(0, 0)).rect[2];
    let long_column = element(&app, &code_cell_key(1, 0)).rect[2];
    assert!(short_column < long_column);
}

fn keyword_draft(app: &Harness) -> String {
    app.state()
        .inspector
        .editor(Field::Keywords)
        .text
        .text
        .clone()
}

fn keywords(app: &Harness) -> Vec<String> {
    app.state().current_fields().unwrap().keywords.clone()
}

fn start_typing_a_keyword(app: &mut Harness, text: &str, caret: usize) {
    app.command_key('k');
    app.type_text(text);
    app.runtime
        .state
        .inspector
        .editor_mut(Field::Keywords)
        .text
        .set_selection(caret, caret);
}

#[test]
fn half_typed_keyword_text_survives_opening_the_window_and_the_paste_lands_at_the_caret() {
    let (mut app, _files) = app_with_codes();
    let keywords_before = keywords(&app);
    start_typing_a_keyword(&mut app, "Hello world", 5);

    show_codes(&mut app);
    assert_eq!(keywords(&app), keywords_before);
    assert_eq!(keyword_draft(&app), "Hello world");
    app.press(Key::Right);
    app.press(Key::Enter);

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(keywords(&app), keywords_before);
    assert_eq!(keyword_draft(&app), "HelloFCE world");
    let editor = &app.state().inspector.editor(Field::Keywords).text;
    assert_eq!(editor.range(), (8, 8));
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
    app.press(Key::Enter);
    assert_eq!(
        keywords(&app).last().map(String::as_str),
        Some("HelloFCE world")
    );
}

#[test]
fn a_double_click_pastes_into_the_keyword_draft_replacing_its_selection() {
    let (mut app, _files) = app_with_codes();
    start_typing_a_keyword(&mut app, "Hi you", 3);
    app.runtime
        .state
        .inspector
        .editor_mut(Field::Keywords)
        .text
        .set_selection(3, 6);
    show_codes(&mut app);

    app.click("code-cell-1-3");
    app.click("code-cell-1-3");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(keyword_draft(&app), "Hi Jane Doe");
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
}

#[test]
fn escape_keeps_the_keyword_draft() {
    let (mut app, _files) = app_with_codes();
    let keywords_before = keywords(&app);
    start_typing_a_keyword(&mut app, "half typ", 8);

    show_codes(&mut app);
    app.press(Key::Escape);

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(keyword_draft(&app), "half typ");
    assert_eq!(keywords(&app), keywords_before);
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
}

#[test]
fn closing_with_the_cross_keeps_the_keyword_draft_and_returns_to_it() {
    let (mut app, _files) = app_with_codes();
    let keywords_before = keywords(&app);
    start_typing_a_keyword(&mut app, "half typ", 8);
    show_codes(&mut app);

    app.click("close-codes");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(keyword_draft(&app), "half typ");
    assert_eq!(keywords(&app), keywords_before);
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
}

#[test]
fn a_hot_code_is_listed_with_the_photos_value_and_choosing_it_pastes_its_name() {
    let mut app = synthetic(5);
    let _files = load_code_files(
        &mut app,
        &[("codes.txt", "//##\tdesk\n//??\tSports desk\n")],
    );
    start_typing_a_caption(&mut app, "");

    show_codes(&mut app);
    let listed = app.shows_text("[desk]") && app.shows_text("Sports desk");
    app.press(Key::Enter);

    assert!(listed);
    assert_eq!(caption(&app), "[desk]");
}
