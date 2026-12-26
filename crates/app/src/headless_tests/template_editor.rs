use std::path::{Path, PathBuf};

use photorig_core::{ColorLabel, MetadataFields};
use photorig_meta::{
    FieldMode, MetadataTemplate, PhotoMetadata, TemplateLabel, TemplateValue, load_template,
    write_photo_metadata,
};
use rune::{CloseResponse, Key};
use tempfile::TempDir;

use super::metadata::wait_for_the_notice_to_leave;
use super::*;
use crate::metadata::Field;
use crate::state::{Overlay, SettingsTab};

const HARBOUR_TEMPLATE: &str = r#"
[[entry]]
field = "city"
mode = "replace"
value = "Hamburg"
"#;

const CAPTION_TEMPLATE: &str = r#"
[[entry]]
field = "description"
mode = "replace"
value = "Shot as {filenamebase}"
"#;

fn saved_template(app: &Harness, name: &str, contents: &str) -> PathBuf {
    let folder = app.config_file("templates");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, contents).unwrap();
    path
}

fn read(path: &Path) -> MetadataTemplate {
    load_template(path).unwrap()
}

fn value_of(template: &MetadataTemplate, field: Field) -> Option<TemplateValue> {
    template
        .entries
        .iter()
        .find(|entry| entry.field == field)
        .map(|entry| entry.value.clone())
}

fn text_value(text: &str) -> Option<TemplateValue> {
    Some(TemplateValue::Text(text.to_owned()))
}

fn fields_of(app: &Harness, index: usize) -> photorig_core::MetadataFields {
    let photo = app.state().photos.records()[index].id;
    app.state().metadata.fields(photo).unwrap().clone()
}

fn folder_with_one_photo(fields: MetadataFields) -> TempDir {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:09")]);
    let metadata = PhotoMetadata {
        fields,
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&folder.path().join("a.jpg"), &metadata).unwrap();
    folder
}

fn edit_from_picker(app: &mut Harness, position: usize) {
    app.click("template-name");
    app.click(&format!("template-edit{position}"));
}

fn new_template(app: &mut Harness) {
    app.command_key('t');
    app.click("template-new");
}

fn type_into(app: &mut Harness, key: &str, typed: &str) {
    app.click(key);
    app.type_text(typed);
}

fn replace_city(app: &mut Harness, typed: &str) {
    app.click("value-city");
    app.command_key('a');
    app.type_text(typed);
}

fn show_tab(app: &mut Harness, title: &str) {
    let [left, top, width, height] = rect_of(app, "editor-tabs");
    let tab = app
        .runtime
        .elements()
        .into_iter()
        .filter(|element| element.text.as_deref() == Some(title))
        .map(|element| {
            let [x, y, width, height] = element.rect;
            (x + width / 2.0, y + height / 2.0)
        })
        .find(|&(x, y)| (left..left + width).contains(&x) && (top..top + height).contains(&y))
        .unwrap_or_else(|| panic!("no tab {title:?}"));
    app.click_at(tab);
}

fn save_to(app: &mut Harness, button: &str, chosen: &Path) {
    app.click(button);
    app.runtime
        .resolve_file_dialog(Some(chosen.to_owned()))
        .unwrap();
    app.settle();
}

fn cancel_the_dialog(app: &mut Harness) {
    app.runtime.resolve_file_dialog(None).unwrap();
    app.settle();
}

fn is_ticked(app: &Harness, field: Field) -> bool {
    app.state()
        .overlay
        .template_editor()
        .unwrap()
        .draft
        .row(field)
        .included
}

#[test]
fn the_picker_opens_a_template_in_the_editor() {
    let mut app = synthetic(3);
    saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);

    edit_from_picker(&mut app, 0);
    show_tab(&mut app, "Location");

    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));
    assert!(app.shows_text("harbour") && app.shows_text("toml"));
    assert!(is_ticked(&app, Field::City));
    assert!(app.shows_text("Hamburg"));
}

#[test]
fn a_new_template_is_saved_as_photo_mechanic_xmp_by_default() {
    let mut app = synthetic(3);
    let target = tempfile::tempdir().unwrap();
    new_template(&mut app);
    assert!(app.shows_text("Untitled"));

    type_into(&mut app, "value-headline", "Cup final");
    type_into(&mut app, "value-keywords", "football,derby");
    save_to(&mut app, "editor-save", &target.path().join("cup"));

    let written = target.path().join("cup.xmp");
    let template = read(&written);
    assert_eq!(
        value_of(&template, Field::Headline),
        text_value("Cup final")
    );
    assert_eq!(
        value_of(&template, Field::Keywords),
        Some(TemplateValue::List(vec!["football".into(), "derby".into()]))
    );
    assert_eq!(template.entries.len(), 2);
    assert_eq!(
        app.state().metadata_tools.recent_templates.recent.first(),
        Some(&written)
    );
    assert!(app.shows_text("cup") && !app.shows_text("Untitled"));
}

#[test]
fn cancelling_the_save_dialog_keeps_the_new_template_unsaved() {
    let mut app = synthetic(3);
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");

    app.click("editor-save");
    cancel_the_dialog(&mut app);

    assert!(app.shows_text("Untitled"));
    assert!(app.state().overlay.template_editor().unwrap().is_dirty());
}

#[test]
fn save_writes_back_to_the_opened_file_and_reloads_the_active_template() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    let active = harbour.clone();
    app.runtime
        .update(move |state, _| state.set_metadata_template(Some(active)));
    edit_from_picker(&mut app, 0);
    show_tab(&mut app, "Location");

    replace_city(&mut app, "Bremen");
    app.click("editor-save");

    assert_eq!(value_of(&read(&harbour), Field::City), text_value("Bremen"));
    app.click("editor-close");
    app.click("apply-template");
    assert_eq!(fields_of(&app, 0).city.as_deref(), Some("Bremen"));
}

#[test]
fn save_as_writes_a_copy_and_continues_with_it() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.toml");
    edit_from_picker(&mut app, 0);
    show_tab(&mut app, "Location");
    replace_city(&mut app, "Bremen");

    save_to(&mut app, "editor-save-as", &copy);

    assert_eq!(
        value_of(&read(&harbour), Field::City),
        text_value("Hamburg")
    );
    assert_eq!(value_of(&read(&copy), Field::City), text_value("Bremen"));
    assert!(app.state().overlay.template_editor().unwrap().edits(&copy));
    assert!(!app.state().overlay.template_editor().unwrap().is_dirty());
}

#[test]
fn save_as_does_not_overwrite_a_file_the_dialog_never_named() {
    let mut app = synthetic(3);
    let elsewhere = tempfile::tempdir().unwrap();
    let existing = elsewhere.path().join("kept.xmp");
    std::fs::write(&existing, "keep me").unwrap();
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");

    save_to(&mut app, "editor-save-as", &elsewhere.path().join("kept"));

    assert_eq!(std::fs::read_to_string(&existing).unwrap(), "keep me");
    assert!(app.shows_text("Template not saved"));
}

#[test]
fn switching_with_unsaved_changes_asks_and_cancel_stays() {
    let mut app = synthetic(3);
    saved_template(&app, "a-harbour.toml", HARBOUR_TEMPLATE);
    let caption = saved_template(&app, "b-caption.toml", CAPTION_TEMPLATE);
    edit_from_picker(&mut app, 0);
    type_into(&mut app, "value-headline", "Cup final");

    app.click("editor-template1");
    assert!(app.shows("unsaved-prompt"));
    app.click("unsaved-cancel");

    assert!(
        !app.shows("unsaved-prompt")
            && !app
                .state()
                .overlay
                .template_editor()
                .unwrap()
                .edits(&caption)
    );
    assert!(app.shows_text("Cup final"));
}

#[test]
fn discarding_unsaved_changes_switches_without_writing() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "a-harbour.toml", HARBOUR_TEMPLATE);
    let caption = saved_template(&app, "b-caption.toml", CAPTION_TEMPLATE);
    edit_from_picker(&mut app, 0);
    type_into(&mut app, "value-headline", "Cup final");

    app.click("editor-template1");
    app.click("unsaved-discard");

    assert!(
        app.state()
            .overlay
            .template_editor()
            .unwrap()
            .edits(&caption)
    );
    assert_eq!(value_of(&read(&harbour), Field::Headline), None);
}

#[test]
fn saving_unsaved_changes_writes_them_before_switching() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "a-harbour.toml", HARBOUR_TEMPLATE);
    let caption = saved_template(&app, "b-caption.toml", CAPTION_TEMPLATE);
    edit_from_picker(&mut app, 0);
    type_into(&mut app, "value-headline", "Cup final");

    app.click("editor-template1");
    app.click("unsaved-save");

    assert!(
        app.state()
            .overlay
            .template_editor()
            .unwrap()
            .edits(&caption)
    );
    assert_eq!(
        value_of(&read(&harbour), Field::Headline),
        text_value("Cup final")
    );
}

#[test]
fn escape_asks_before_closing_an_edited_template() {
    let mut app = synthetic(3);
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");

    app.press(Key::Escape);
    app.press(Key::Escape);
    assert!(app.shows("unsaved-prompt"));
    app.press(Key::Escape);
    assert!(!app.shows("unsaved-prompt"));
    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));

    app.click("editor-close");
    app.click("unsaved-discard");
    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn pressing_outside_the_editor_asks_about_unsaved_changes() {
    let mut app = synthetic(3);
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");

    app.click_at((5.0, 5.0));

    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));
    assert!(app.shows("unsaved-prompt"));
}

#[test]
fn closing_the_window_asks_about_an_unsaved_template() {
    let mut app = synthetic(3);
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");

    let mut response = None;
    app.runtime
        .update(|state, _| response = Some(state.ask_before_closing()));
    app.settle();

    assert_eq!(response, Some(CloseResponse::Defer));
    assert!(app.shows("unsaved-prompt"));
}

#[test]
fn closing_the_window_brings_back_an_edit_left_unsaved_by_apply() {
    let mut app = synthetic(3);
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");
    app.click("editor-apply");
    assert!(!app.shows("template-editor"));

    let mut response = None;
    app.runtime
        .update(|state, _| response = Some(state.ask_before_closing()));
    app.settle();

    assert_eq!(response, Some(CloseResponse::Defer));
    assert!(app.shows("unsaved-prompt"));
}

#[test]
fn settings_opening_over_an_edited_template_keeps_the_edit() {
    let mut app = synthetic(3);
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");

    app.runtime
        .update(|state, _| state.open_settings(SettingsTab::Upload));
    let mut response = None;
    app.runtime
        .update(|state, _| response = Some(state.ask_before_closing()));
    app.settle();

    assert_eq!(response, Some(CloseResponse::Defer));
    assert!(app.shows("unsaved-prompt"));
}

#[test]
fn the_preview_stays_on_when_the_editor_is_opened_again() {
    let mut app = synthetic(3);
    saved_template(&app, "caption.toml", CAPTION_TEMPLATE);
    edit_from_picker(&mut app, 0);
    app.click("editor-preview");
    app.click("editor-close");

    edit_from_picker(&mut app, 0);

    assert!(app.shows("preview-description"));
}

#[test]
fn from_photo_ticks_the_fields_the_photo_has() {
    let folder = folder_with_one_photo(MetadataFields {
        headline: Some("Floodlights".into()),
        ..MetadataFields::default()
    });
    let mut app = open(&folder);
    new_template(&mut app);
    show_tab(&mut app, "Location");
    type_into(&mut app, "value-city", "Typed before");

    app.click("editor-from-photo");

    assert!(!is_ticked(&app, Field::City));
    assert!(is_ticked(&app, Field::Headline));
    show_tab(&mut app, "Description");
    assert!(app.shows_text("Floodlights"));
}

#[test]
fn preview_expands_tokens_for_the_selected_photo() {
    let mut app = synthetic(3);
    saved_template(&app, "caption.toml", CAPTION_TEMPLATE);
    edit_from_picker(&mut app, 0);
    assert!(!app.shows("preview-description"));

    app.click("editor-preview");

    let name = app.state().photos.image_name(app.state().browsing.cursor());
    let stem = Path::new(&name).file_stem().unwrap().to_string_lossy();
    assert!(app.shows("preview-description"));
    assert!(app.shows_text(&format!("Shot as {stem}")));
}

#[test]
fn apply_writes_every_selected_photo_and_undo_takes_it_back() {
    let mut app = synthetic(5);
    saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    app.click("c0");
    app.click_holding("c2", shift());
    let before: Vec<_> = (0..3).map(|index| fields_of(&app, index).city).collect();
    edit_from_picker(&mut app, 0);
    assert!(app.shows_text("Apply to 3"));

    app.click("editor-apply");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    for index in 0..3 {
        assert_eq!(fields_of(&app, index).city.as_deref(), Some("Hamburg"));
    }
    assert!(app.shows_text("Applied 1 field to 3 photos"));
    app.click_text("Undo");
    let after: Vec<_> = (0..3).map(|index| fields_of(&app, index).city).collect();
    assert_eq!(after, before);
}

#[test]
fn applying_an_unsaved_edit_keeps_it_for_the_next_time_the_editor_opens() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    edit_from_picker(&mut app, 0);
    show_tab(&mut app, "Location");
    replace_city(&mut app, "Bremen");

    app.click("editor-apply");
    wait_for_the_notice_to_leave(&mut app);
    edit_from_picker(&mut app, 0);

    assert_eq!(fields_of(&app, 0).city.as_deref(), Some("Bremen"));
    assert_eq!(
        value_of(&read(&harbour), Field::City),
        text_value("Hamburg")
    );
    assert!(
        app.state().overlay.template_editor().unwrap().is_dirty() && !app.shows("unsaved-prompt")
    );
}

#[test]
fn a_ticked_empty_field_clears_it_on_the_photos() {
    let folder = folder_with_one_photo(MetadataFields {
        city: Some("Hamburg".into()),
        ..MetadataFields::default()
    });
    let mut app = open(&folder);
    new_template(&mut app);
    show_tab(&mut app, "Location");

    app.click("include-city");
    app.click("editor-apply");

    assert_eq!(fields_of(&app, 0).city, None);
}

#[test]
fn the_mode_menu_changes_how_a_field_is_applied() {
    let mut app = synthetic(3);
    let target = tempfile::tempdir().unwrap();
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");

    app.click_text("Replace");
    app.click_text("Fill empty");
    save_to(&mut app, "editor-save", &target.path().join("modes.toml"));

    let template = read(&target.path().join("modes.toml"));
    assert_eq!(template.entries[0].mode, FieldMode::FillEmpty);
}

#[test]
fn escape_closes_an_open_mode_menu_and_leaves_the_editor_open() {
    let mut app = synthetic(3);
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");
    app.press(Key::Escape);
    app.click_text("Replace");
    assert!(app.shows_text("Fill empty"));

    app.press(Key::Escape);

    assert!(!app.shows_text("Fill empty") && !app.shows("unsaved-prompt"));
    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));
}

#[test]
fn saving_when_asked_before_quitting_writes_the_new_template() {
    let mut app = synthetic(3);
    let target = tempfile::tempdir().unwrap();
    new_template(&mut app);
    type_into(&mut app, "value-headline", "Cup final");
    app.runtime.update(|state, _| {
        state.ask_before_closing();
    });
    app.settle();

    save_to(&mut app, "unsaved-save", &target.path().join("kept"));

    assert_eq!(
        value_of(&read(&target.path().join("kept.xmp")), Field::Headline),
        text_value("Cup final")
    );
    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn marks_are_set_only_when_ticked() {
    let mut app = synthetic(3);
    let target = tempfile::tempdir().unwrap();
    new_template(&mut app);
    show_tab(&mut app, "Marks");

    app.click("template-rating-4");
    app.click("template-label-Green");
    save_to(&mut app, "editor-save", &target.path().join("marks"));

    let template = read(&target.path().join("marks.xmp"));
    assert_eq!(template.rating, Some(4));
    assert_eq!(
        template.label,
        Some(TemplateLabel::Color(ColorLabel::Green))
    );
    assert_eq!(template.tagged, None);
}

#[test]
fn settings_opens_the_active_template_and_closing_returns_there() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    let active = harbour.clone();
    app.runtime
        .update(move |state, _| state.set_metadata_template(Some(active)));
    app.command_key(',');
    app.click("tab-metadata");

    app.click("template-edit");
    assert!(
        app.state()
            .overlay
            .template_editor()
            .unwrap()
            .edits(&harbour)
    );
    app.click("editor-close");

    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::Metadata
    );
}

#[test]
fn the_template_name_menu_in_the_panel_opens_the_editor() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    let active = harbour.clone();
    app.runtime
        .update(move |state, _| state.set_metadata_template(Some(active)));
    app.settle();

    let (x, y) = app.position("template-name");
    app.runtime.secondary_down(x, y);
    app.runtime.secondary_up(x, y);
    app.settle();
    app.click("template-menu-edit");

    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));
    assert!(
        app.state()
            .overlay
            .template_editor()
            .unwrap()
            .edits(&harbour)
    );
}

#[test]
fn a_template_that_cannot_be_read_does_not_open_the_editor() {
    let mut app = synthetic(3);
    saved_template(&app, "broken.toml", "[[entry]]\nfield = ");

    edit_from_picker(&mut app, 0);

    assert!(matches!(app.state().overlay.top, Overlay::TemplatePicker));
    assert!(app.shows_text("Unreadable template"));
}

fn forget_buttons(app: &Harness) -> Vec<String> {
    app.runtime
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .filter(|key| key.starts_with("editor-forget"))
        .collect()
}

fn listed_in_the_editor(app: &Harness) -> Vec<PathBuf> {
    let choices = &app.state().overlay.template_editor().unwrap().choices;
    choices.iter().map(|choice| choice.path.clone()).collect()
}

fn listed_in_the_picker(app: &mut Harness) -> Vec<PathBuf> {
    app.click("template-name");
    let listed = app
        .state()
        .metadata_tools
        .template_choices()
        .iter()
        .map(|choice| choice.path.clone())
        .collect();
    app.press(Key::Escape);
    listed
}

fn restart_with_photos(app: Harness) -> Harness {
    let Harness { runtime, config } = app;
    drop(runtime);
    synthetic_with_config(3, config)
}

fn new_template_from_the_picker(app: &mut Harness) {
    app.click("template-name");
    app.click("template-new");
}

fn browse_in_the_picker(app: &mut Harness, chosen: &Path) {
    app.click("template-name");
    app.click("template-browse-file");
    app.runtime
        .resolve_file_dialog(Some(chosen.to_owned()))
        .unwrap();
    app.settle();
}

#[test]
fn the_cross_forgets_a_template_from_the_list_and_the_picker_until_a_restart_and_beyond() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    let caption = saved_template(&app, "caption.toml", CAPTION_TEMPLATE);
    new_template_from_the_picker(&mut app);

    app.click("editor-forget1");

    assert_eq!(listed_in_the_editor(&app), std::slice::from_ref(&caption));
    app.click("editor-close");
    assert_eq!(
        listed_in_the_picker(&mut app),
        std::slice::from_ref(&caption)
    );
    let mut app = restart_with_photos(app);
    assert_eq!(listed_in_the_picker(&mut app), [caption]);
    assert!(harbour.is_file());
}

#[test]
fn the_cross_does_not_open_the_template_it_forgets() {
    let mut app = synthetic(3);
    saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    saved_template(&app, "caption.toml", CAPTION_TEMPLATE);
    edit_from_picker(&mut app, 0);
    let opened = app
        .state()
        .overlay
        .template_editor()
        .unwrap()
        .file
        .as_ref()
        .unwrap()
        .path
        .clone();

    app.click("editor-forget1");

    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));
    assert!(
        app.state()
            .overlay
            .template_editor()
            .unwrap()
            .edits(&opened)
    );
    assert_eq!(listed_in_the_editor(&app), [opened]);
}

#[test]
fn the_open_template_and_new_template_have_no_cross() {
    let mut app = synthetic(3);
    saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    saved_template(&app, "caption.toml", CAPTION_TEMPLATE);

    new_template_from_the_picker(&mut app);
    assert_eq!(forget_buttons(&app), ["editor-forget0", "editor-forget1"]);
    app.click("editor-template1");
    assert_eq!(forget_buttons(&app), ["editor-forget0"]);
}

#[test]
fn browsing_to_a_forgotten_template_brings_it_back() {
    let mut app = synthetic(3);
    let elsewhere = tempfile::tempdir().unwrap();
    let browsed = elsewhere.path().join("away.toml");
    std::fs::write(&browsed, HARBOUR_TEMPLATE).unwrap();
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    browse_in_the_picker(&mut app, &browsed);
    new_template_from_the_picker(&mut app);

    app.click("editor-forget0");
    app.click("editor-forget0");
    app.click("editor-close");
    assert!(listed_in_the_picker(&mut app).is_empty());

    browse_in_the_picker(&mut app, &harbour);
    browse_in_the_picker(&mut app, &browsed);
    assert_eq!(listed_in_the_picker(&mut app), [harbour, browsed]);
}

#[test]
fn forgetting_the_active_template_leaves_it_active() {
    let mut app = synthetic(3);
    let harbour = saved_template(&app, "harbour.toml", HARBOUR_TEMPLATE);
    let active = harbour.clone();
    app.runtime
        .update(move |state, _| state.set_metadata_template(Some(active)));
    new_template_from_the_picker(&mut app);

    app.click("editor-forget0");

    assert!(listed_in_the_editor(&app).is_empty());
    assert_eq!(
        app.state().metadata_tools.active_template_file,
        Some(harbour)
    );
}
