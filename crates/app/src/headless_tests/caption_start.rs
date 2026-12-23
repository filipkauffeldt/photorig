use rune::Key;
use tempfile::TempDir;

use super::metadata::{caption, captioned_folder};
use super::problem_details::shown_details;
use super::*;
use crate::state::Overlay;

const FIRST_PHOTO: &str = "b.jpg";

fn first_photo_captioned(text: &str) -> (TempDir, Harness) {
    let folder = captioned_folder(&[(FIRST_PHOTO, text)]);
    let mut app = open(&folder);
    if !text.is_empty() {
        app.wait_until("the caption", |state| {
            (state.current_fields()).is_some_and(|fields| fields.description.is_some())
        });
    }
    (folder, app)
}

fn open_metadata_settings(app: &mut Harness) {
    app.command_key(',');
    app.click("tab-metadata");
}

fn add_rule_reading(app: &mut Harness, value: &str) {
    app.click("caption-start-add");
    app.type_text(value);
}

fn retype_rule(app: &mut Harness, position: usize, value: &str) {
    app.click(&format!("caption-rule-value{position}"));
    app.command_key('a');
    app.type_text(value);
}

fn choose_kind(app: &mut Harness, position: usize, kind: &str) {
    let [left, top, width, height] = rect_of(app, &format!("caption-rule-kind{position}"));
    let segment = app
        .runtime
        .elements()
        .into_iter()
        .filter(|element| element.text.as_deref() == Some(kind))
        .map(|element| element.rect)
        .find(|[x, y, ..]| (left..left + width).contains(x) && (top..top + height).contains(y))
        .unwrap_or_else(|| panic!("no segment {kind:?}"));
    let [x, y, segment_width, segment_height] = segment;
    app.click_at((x + segment_width / 2.0, y + segment_height / 2.0));
}

fn text_of(app: &Harness, key: &str) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
}

fn preview(app: &Harness) -> (String, String) {
    let part = |key| text_of(app, key).unwrap_or_default();
    (part("caption-start-skipped"), part("caption-start-rest"))
}

fn parts(skipped: &str, rest: &str) -> (String, String) {
    (skipped.to_owned(), rest.to_owned())
}

fn caption_with_a_mark_typed_after_mod_i(app: &mut Harness) -> String {
    if matches!(app.state().overlay.top, Overlay::Settings(_)) {
        app.click("close-settings");
    }
    app.command_key('i');
    app.type_text("^");
    caption(app)
}

#[test]
fn mod_i_skips_a_leading_date_before_anything_is_set_up() {
    let (_folder, mut app) = first_photo_captioned("20261201 Fans");

    assert_eq!(
        caption_with_a_mark_typed_after_mod_i(&mut app),
        "20261201 ^Fans"
    );
}

#[test]
fn a_rule_added_in_settings_takes_typing_at_once_and_stacks_for_the_next_mod_i() {
    let (_folder, mut app) = first_photo_captioned("EXCLUSIVE: 20261201 Fans");
    open_metadata_settings(&mut app);

    add_rule_reading(&mut app, "EXCLUSIVE:");

    assert_eq!(preview(&app), parts("EXCLUSIVE: 20261201 ", "Fans"));
    assert!(app.saved_settings().contains("EXCLUSIVE:"));
    assert_eq!(
        caption_with_a_mark_typed_after_mod_i(&mut app),
        "EXCLUSIVE: 20261201 ^Fans"
    );
}

#[test]
fn editing_a_rules_value_and_kind_applies_at_once_and_survives_a_restart() {
    let (_folder, mut app) = first_photo_captioned("A+ Fans");
    open_metadata_settings(&mut app);

    retype_rule(&mut app, 0, "A+");
    assert_eq!(preview(&app), parts("", "A+ Fans"));
    choose_kind(&mut app, 0, "Text");
    assert_eq!(preview(&app), parts("A+ ", "Fans"));

    let mut reopened = restart(app);
    reopened.wait_until("the caption", |state| {
        (state.current_fields()).is_some_and(|fields| fields.description.is_some())
    });
    assert_eq!(
        caption_with_a_mark_typed_after_mod_i(&mut reopened),
        "A+ ^Fans"
    );
}

#[test]
fn removing_every_rule_puts_the_caret_at_the_start_and_stays_removed_after_a_restart() {
    let (_folder, mut app) = first_photo_captioned("20261201 Fans");
    open_metadata_settings(&mut app);

    app.click("caption-rule-remove0");

    assert!(!app.shows("caption-rule-value0"));
    assert!(!app.shows("caption-start-preview"));
    let mut reopened = restart(app);
    open_metadata_settings(&mut reopened);
    assert!(!reopened.shows("caption-rule-value0"));
    assert_eq!(
        caption_with_a_mark_typed_after_mod_i(&mut reopened),
        "^20261201 Fans"
    );
}

#[test]
fn removing_one_rule_leaves_the_others_in_their_rows() {
    let (_folder, mut app) = first_photo_captioned("EXCLUSIVE: 20261201 Fans");
    open_metadata_settings(&mut app);
    add_rule_reading(&mut app, "EXCLUSIVE:");

    app.click("caption-rule-remove0");

    assert!(!app.shows("caption-rule-value1"));
    assert_eq!(preview(&app), parts("EXCLUSIVE: ", "20261201 Fans"));
    retype_rule(&mut app, 0, "EXCLUSIVE: 2026");
    assert_eq!(preview(&app), parts("", "EXCLUSIVE: 20261201 Fans"));
}

#[test]
fn an_invalid_pattern_reads_short_explains_itself_behind_the_icon_and_leaves_the_rest_working() {
    let (_folder, mut app) = first_photo_captioned("EXCLUSIVE: Fans");
    open_metadata_settings(&mut app);
    add_rule_reading(&mut app, "EXCLUSIVE:");

    retype_rule(&mut app, 0, r"\d{6(");

    assert!(app.shows_text("Invalid pattern"));
    assert_eq!(preview(&app), parts("EXCLUSIVE: ", "Fans"));
    assert_eq!(shown_details(&app), None);
    app.click("caption-rule0-details");
    let details = shown_details(&app).expect("the details are open");
    assert!(details.contains("regex parse error"), "{details}");
    app.press(Key::Escape);
    assert_eq!(shown_details(&app), None);
    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    retype_rule(&mut app, 0, r"\d{6}");
    assert!(!app.shows_text("Invalid pattern"));
}

#[test]
fn the_preview_falls_back_to_a_sample_caption_when_the_selected_photo_has_none() {
    let (_folder, mut app) = first_photo_captioned("");

    open_metadata_settings(&mut app);

    assert_eq!(
        preview(&app),
        parts("20261201 ", "Supporters arrive at the ground")
    );
}
