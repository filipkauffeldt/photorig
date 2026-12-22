use photorig_core::MetadataFields;
use photorig_meta::{PhotoMetadata, write_photo_metadata};
use rune::Key;
use tempfile::TempDir;

use super::*;
use crate::metadata::Field;

fn set_keywords(app: &mut Harness, index: usize, keywords: &[&str]) {
    let fields = MetadataFields {
        keywords: keywords.iter().map(|word| (*word).to_owned()).collect(),
        ..MetadataFields::default()
    };
    app.runtime.update(move |state, _| {
        let Some(record) = state.photos.record(index) else {
            return;
        };
        let photo = record.id;
        let path = record.path.clone();
        if !state.metadata.is_open(photo) {
            state.metadata.open(photo, &path, None).unwrap();
        }
        state.metadata.write(vec![(photo, fields)]);
    });
    app.settle();
}

fn staged_app() -> Harness {
    let mut app = synthetic(3);
    app.click("c0");
    set_keywords(&mut app, 0, &["football"]);
    set_keywords(&mut app, 1, &["Bus", "team bus", "Bundesliga"]);
    set_keywords(&mut app, 2, &["Bus", "team bus", "Buses"]);
    app.wait_for_the_current_fields();
    app
}

fn suggestion_labels(app: &Harness) -> Vec<String> {
    let mut rows: Vec<(usize, String)> = app
        .runtime
        .elements()
        .into_iter()
        .filter_map(|element| {
            let position = element
                .key
                .as_deref()?
                .strip_prefix("keyword-suggestion-")?
                .parse()
                .ok()?;
            Some((position, element.label.unwrap_or_default()))
        })
        .collect();
    rows.sort_by_key(|(position, _)| *position);
    rows.into_iter().map(|(_, label)| label).collect()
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
    app.state()
        .current_fields()
        .map(|fields| fields.keywords.clone())
        .unwrap_or_default()
}

fn type_keyword_query(app: &mut Harness, typed: &str) {
    app.command_key('k');
    app.type_text(typed);
    app.settle();
}

fn clear_keyword_query(app: &mut Harness) {
    app.command_key('a');
    app.press(Key::Backspace);
    app.settle();
}

fn leave_keywords(app: &mut Harness) {
    clear_keyword_query(app);
    app.press(Key::Escape);
    app.settle();
}

fn add_jpeg_with_keywords(folder: &TempDir, name: &str, time: &str, keywords: &[&str]) {
    let path = folder.path().join(name);
    std::fs::write(&path, jpeg_taken_with("NIKON Z 6", time, 1)).unwrap();
    let metadata = PhotoMetadata {
        fields: MetadataFields {
            keywords: keywords.iter().map(|word| (*word).to_owned()).collect(),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&path, &metadata).unwrap();
}

fn wait_until_photos_are_read(app: &mut Harness) {
    app.wait_until("the photo metadata", |state| {
        state.photos.has_read_every_photo()
    });
}

#[test]
fn arrow_keys_choose_the_original_spelling_and_keep_focus() {
    let mut app = staged_app();
    type_keyword_query(&mut app, "bu");

    assert_eq!(
        suggestion_labels(&app),
        ["Bus", "Bundesliga", "Buses", "team bus"]
    );
    app.press(Key::Down);
    app.press(Key::Down);
    app.press(Key::Up);
    app.press(Key::Down);
    app.press(Key::Enter);
    app.settle();

    assert_eq!(keywords(&app), ["football", "Bundesliga"]);
    assert_eq!(keyword_draft(&app), "");
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
    assert!(!app.shows("keyword-suggestions"));
}

#[test]
fn clicking_a_suggestion_adds_it_without_the_half_typed_text() {
    let mut app = staged_app();
    type_keyword_query(&mut app, "bu");

    app.click("keyword-suggestion-3");

    assert_eq!(keywords(&app), ["football", "team bus"]);
    assert_eq!(keyword_draft(&app), "");
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
}

#[test]
fn enter_with_nothing_chosen_adds_what_was_typed() {
    let mut app = staged_app();
    type_keyword_query(&mut app, "bu");

    app.press(Key::Enter);
    app.settle();

    assert_eq!(keywords(&app), ["football", "bu"]);
    assert_eq!(keyword_draft(&app), "");
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
}

#[test]
fn escape_closes_the_list_before_leaving_the_field() {
    let mut app = staged_app();
    type_keyword_query(&mut app, "bu");

    app.press(Key::Escape);
    assert!(!app.shows("keyword-suggestions"));
    assert_eq!(app.state().focused_field(), Some(Field::Keywords));
    assert_eq!(keyword_draft(&app), "bu");
    assert_eq!(keywords(&app), ["football"]);

    app.press(Key::Escape);
    app.settle();
    assert_eq!(app.state().focused_field(), None);
    assert_eq!(keywords(&app), ["football", "bu"]);
    assert_eq!(keyword_draft(&app), "");
}

#[test]
fn leaving_the_field_adds_the_typed_text_not_the_highlighted_suggestion() {
    let mut app = staged_app();
    type_keyword_query(&mut app, "bu");
    app.press(Key::Down);

    app.click("field-description");

    assert_eq!(keywords(&app), ["football", "bu"]);
    assert_eq!(app.state().focused_field(), Some(Field::Description));
}

#[test]
fn a_dialog_hides_the_list_and_enter_in_it_adds_no_keyword() {
    let mut app = staged_app();
    type_keyword_query(&mut app, "bu");
    app.press(Key::Down);

    app.command_key(',');
    assert!(app.shows("settings"));
    assert!(!app.shows("keyword-suggestions"));
    let before_enter = keywords(&app);
    app.press(Key::Enter);
    assert_eq!(keywords(&app), before_enter);
    assert!(!keywords(&app).contains(&"Bus".to_owned()));
    app.command_key(',');
    assert!(!app.shows("settings"));
}

#[test]
fn a_keyword_added_on_one_photo_is_suggested_on_the_next_and_gone_after_undo() {
    let mut app = synthetic(2);
    app.click("c0");
    set_keywords(&mut app, 0, &["football"]);
    set_keywords(&mut app, 1, &["fans"]);
    app.wait_for_the_current_fields();
    type_keyword_query(&mut app, "beta");
    assert!(!app.shows("keyword-suggestions"));
    app.press(Key::Enter);
    app.settle();
    assert_eq!(keywords(&app), ["football", "beta"]);

    app.click("c1");
    app.wait_for_the_current_fields();
    type_keyword_query(&mut app, "be");
    assert_eq!(suggestion_labels(&app), ["beta"]);

    leave_keywords(&mut app);
    app.command_key('z');
    app.settle();
    type_keyword_query(&mut app, "be");
    assert!(!app.shows("keyword-suggestions"));
}

#[test]
fn a_photo_removed_by_a_refresh_no_longer_counts() {
    let folder = tempfile::tempdir().unwrap();
    add_jpeg_with_keywords(&folder, "a.jpg", "2026:12:01 10:00:00", &["fans"]);
    add_jpeg_with_keywords(&folder, "b.jpg", "2026:12:01 10:00:01", &["bravo"]);
    let mut app = open(&folder);
    wait_until_photos_are_read(&mut app);
    type_keyword_query(&mut app, "br");
    assert_eq!(suggestion_labels(&app), ["bravo"]);

    leave_keywords(&mut app);
    std::fs::remove_file(folder.path().join("b.jpg")).unwrap();
    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| !state.refresh.is_refreshing_folder());
    wait_until_photos_are_read(&mut app);
    app.wait_for_the_current_fields();
    type_keyword_query(&mut app, "br");
    assert!(!app.shows("keyword-suggestions"));
}
