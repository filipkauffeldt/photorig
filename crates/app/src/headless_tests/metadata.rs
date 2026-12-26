use photorig_core::{MetadataFields, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::{Key, Mods};
use tempfile::TempDir;

use super::header_fit::tooltip_over;
use super::*;
use crate::metadata::Field;
use crate::panels::PanelEdge;
use crate::state::{Overlay, SettingsTab};

const PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:09"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:05"),
];

pub(super) fn captioned_folder(captions: &[(&str, &str)]) -> TempDir {
    let folder = photo_folder(PHOTOS);
    for (name, caption) in captions {
        let metadata = PhotoMetadata {
            fields: MetadataFields {
                description: Some((*caption).to_owned()),
                ..MetadataFields::default()
            },
            ..PhotoMetadata::default()
        };
        write_photo_metadata(&folder.path().join(name), &metadata).unwrap();
    }
    folder
}

pub(super) fn saved(app: &mut Harness, folder: &TempDir, name: &str) -> PhotoMetadata {
    app.runtime.state.metadata.wait_for_saves();
    read_photo_metadata(&folder.path().join(name)).unwrap()
}

pub(super) fn caption(app: &Harness) -> String {
    app.state()
        .current_fields()
        .and_then(|fields| fields.description.clone())
        .unwrap_or_default()
}

#[test]
fn a_selection_made_by_clicking_shows_what_the_photos_share() {
    let folder = captioned_folder(&[("a.jpg", "one"), ("b.jpg", "two")]);
    let mut app = open(&folder);

    app.command_key('a');
    app.command_key('i');
    app.command_key('k');

    assert!(app.shows_text("3 selected") && app.shows_text("Differs"));
    assert_eq!(app.state().focused_field(), None);
}

#[test]
fn rating_a_selection_writes_every_photo_to_disk() {
    let folder = captioned_folder(&[("a.jpg", "kept")]);
    let mut app = open(&folder);
    app.command_key('a');

    app.type_text("4");
    app.type_text("t");

    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        let metadata = saved(&mut app, &folder, name);
        assert_eq!(
            (metadata.rating, metadata.tagged),
            (Rating::new(4).unwrap(), true)
        );
    }
    assert_eq!(
        saved(&mut app, &folder, "a.jpg")
            .fields
            .description
            .as_deref(),
        Some("kept")
    );
}

#[test]
fn same_as_previous_takes_the_photo_before_in_the_sort_order() {
    let folder = captioned_folder(&[("b.jpg", "first by time")]);
    let mut app = open(&folder);
    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg", "a.jpg"]);
    app.press(Key::Right);

    app.key_with(
        Key::Command('v'),
        Mods {
            alt: true,
            ..command()
        },
    );

    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "c.jpg"
    );
    app.wait_for_the_current_fields();
    assert_eq!(caption(&app), "first by time");
}

#[test]
fn alt_right_follows_the_visible_order_and_keeps_the_field() {
    let folder = captioned_folder(&[]);
    let mut app = open(&folder);
    app.command_key('i');
    app.type_text("on b");

    app.key_with(
        Key::Right,
        Mods {
            alt: true,
            ..Mods::default()
        },
    );

    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "c.jpg"
    );
    assert_eq!(app.state().focused_field(), Some(Field::Description));
    assert_eq!(
        saved(&mut app, &folder, "b.jpg")
            .fields
            .description
            .as_deref(),
        Some("on b")
    );
}

#[test]
fn opening_another_folder_saves_the_field_being_typed_in() {
    let folder = captioned_folder(&[]);
    let other = captioned_folder(&[("b.jpg", "from the other folder")]);
    let mut app = open(&folder);
    app.command_key('i');
    app.type_text("unsaved");

    app.command_key('o');
    app.answer_folder_dialog(Some(other.path()), false);
    app.wait_for_the_capture_facts();
    app.wait_for_the_current_fields();

    assert_eq!(
        saved(&mut app, &folder, "b.jpg")
            .fields
            .description
            .as_deref(),
        Some("unsaved")
    );
    assert_eq!(caption(&app), "from the other folder");
}

#[test]
fn code_files_chosen_in_settings_apply_to_typing_at_once() {
    let folder = captioned_folder(&[]);
    let codes = folder.path().join("codes.txt");
    std::fs::write(&codes, "jd\tJane Doe\n").unwrap();
    let mut app = open(&folder);

    app.command_key(',');
    app.click("tab-metadata");
    app.click("code-file-add");
    app.runtime.resolve_file_dialog(Some(codes)).unwrap();
    app.settle();
    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::Metadata
    );
    app.click("close-settings");
    app.command_key('i');
    for character in "=jd=".chars() {
        app.type_text(&character.to_string());
    }

    assert_eq!(caption(&app), "Jane Doe");
    assert!(app.saved_settings().contains("codes.txt"));
}

#[test]
fn a_template_chosen_in_settings_is_forgotten_when_it_is_removed() {
    let folder = captioned_folder(&[]);
    let template = folder.path().join("template.toml");
    std::fs::write(
        &template,
        "[[entry]]\nfield = \"headline\"\nmode = \"replace\"\nvalue = \"Derby\"\n",
    )
    .unwrap();
    let mut app = open(&folder);

    app.command_key(',');
    app.click("tab-metadata");
    app.click("template-browse");
    app.runtime.resolve_file_dialog(Some(template)).unwrap();
    app.settle();
    assert!(app.saved_state().active_template.is_some());
    app.click("template-clear");

    assert_eq!(app.saved_state().active_template, None);
}

fn alt() -> Mods {
    Mods {
        alt: true,
        ..Mods::default()
    }
}

#[test]
fn alt_and_a_digit_rate_the_photo_without_leaving_the_caption() {
    let mut app = synthetic(5);
    app.command_key('i');
    app.type_text("Kick");
    let typed = app
        .state()
        .inspector
        .editor(Field::Description)
        .text
        .text
        .clone();

    app.key_with(Key::Text("3".into()), alt());
    app.key_with(Key::Text("0".into()), alt());
    app.key_with(Key::Text("4".into()), alt());

    assert_eq!(
        app.state().photos.records()[0].rating,
        Rating::new(4).unwrap()
    );
    assert_eq!(app.state().focused_field(), Some(Field::Description));
    let after = app
        .state()
        .inspector
        .editor(Field::Description)
        .text
        .text
        .clone();
    assert_eq!(after, typed);
    app.type_text("5");
    assert_eq!(
        app.state().photos.records()[0].rating,
        Rating::new(4).unwrap()
    );
    let with_five = app
        .state()
        .inspector
        .editor(Field::Description)
        .text
        .text
        .clone();
    assert_eq!(with_five.len(), typed.len() + 1);
}

pub(super) fn set_headline_and_city(app: &mut Harness, index: usize, headline: &str, city: &str) {
    let photo = app.state().photos.records()[index].id;
    app.wait_until("the fields to edit", |state| {
        state.metadata.fields(photo).is_some()
    });
    let (headline, city) = (headline.to_owned(), city.to_owned());
    app.runtime.update(move |state, _| {
        let fields = state.metadata.unsaved_fields_mut(photo).unwrap();
        fields.headline = Some(headline);
        fields.city = Some(city);
    });
    app.settle();
}

pub(super) fn fields_of(app: &Harness, index: usize) -> photorig_core::MetadataFields {
    let photo = app.state().photos.records()[index].id;
    app.state().metadata.fields(photo).unwrap().clone()
}

#[test]
fn the_picker_chooses_which_fields_copy_and_paste_carries_only_those() {
    let mut app = synthetic(5);
    app.click("c1");
    app.settle();
    set_headline_and_city(&mut app, 1, "Elsewhere", "Bonn");
    app.click("c0");
    set_headline_and_city(&mut app, 0, "Copied", "Leipzig");
    assert!(app.state().metadata_tools.copied_metadata().is_none());

    app.click("copy-fields");
    app.click("copy-fields-none");
    app.click("copy-field-headline");
    app.press(Key::Escape);
    app.click("copy-metadata");
    app.click("c1");
    app.click("paste-metadata");

    let pasted = fields_of(&app, 1);
    assert_eq!(pasted.headline.as_deref(), Some("Copied"));
    assert_eq!(pasted.city.as_deref(), Some("Bonn"));
    assert!(
        app.saved_settings()
            .contains("copy_fields = [\"headline\"]")
    );
    assert!(app.shows_text("Pasted 1 field to 1 photo"));
    app.click("copy-fields");
    assert!(app.shows("copy-field-headline"));
    app.click("copy-fields-all");
    assert_eq!(
        app.state().settings.copy_fields,
        crate::settings::CopyFields::all()
    );
}

#[test]
fn paste_waits_for_a_copy_and_previous_fills_from_the_photo_before() {
    let mut app = synthetic(5);
    set_headline_and_city(&mut app, 0, "Before", "Leipzig");
    app.click("c1");
    set_headline_and_city(&mut app, 1, "Mine", "Bonn");
    app.click("c1");

    app.click("paste-metadata");
    assert_eq!(fields_of(&app, 1).headline.as_deref(), Some("Mine"));
    app.click("copy-fields");
    app.click("copy-fields-none");
    app.click("copy-field-headline");
    app.press(Key::Escape);
    app.click("previous-metadata");

    let filled = fields_of(&app, 1);
    assert_eq!(filled.headline.as_deref(), Some("Before"));
    assert_eq!(filled.city.as_deref(), Some("Bonn"));
    app.click_text("Undo");
    assert_eq!(fields_of(&app, 1).headline.as_deref(), Some("Mine"));
}

#[test]
fn undo_in_a_notice_works_while_the_copy_fields_popover_is_open() {
    let mut app = synthetic(5);
    set_headline_and_city(&mut app, 0, "Before", "Leipzig");
    app.click("c1");
    set_headline_and_city(&mut app, 1, "Mine", "Bonn");
    app.click("previous-metadata");
    app.click("copy-fields");

    app.click_text("Undo");

    assert_eq!(fields_of(&app, 1).headline.as_deref(), Some("Mine"));
    assert!(matches!(app.state().overlay.top, Overlay::CopyFields));
}

const CHEMNITZ_TEMPLATE: &str = r#"
[[entry]]
field = "city"
mode = "replace"
value = "Chemnitz"
"#;

const MATCH_TEMPLATE: &str = r#"
[[entry]]
field = "description"
mode = "replace"
value = "{camera} {filenamebase}"

[[entry]]
field = "city"
mode = "replace"
value = "Leipzig"
"#;

fn saved_template(app: &Harness, name: &str, contents: &str) -> std::path::PathBuf {
    let folder = app.config_file("templates");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, contents).unwrap();
    path
}

fn select_first_three(app: &mut Harness) {
    app.click("c0");
    app.click_holding("c2", shift());
}

fn city_in(app: &Harness, index: usize) -> Option<String> {
    fields_of(app, index).city
}

#[test]
fn applying_a_template_fills_every_selected_photo_from_its_own_name_as_one_undo_step() {
    let mut app = synthetic(5);
    let template = saved_template(&app, "match.toml", MATCH_TEMPLATE);
    app.click("c3");
    let untouched = fields_of(&app, 3);
    select_first_three(&mut app);

    app.click("apply-template");
    assert!(app.shows_text("match") && app.shows("template0"));
    app.click("template0");

    for index in 0..3 {
        let fields = fields_of(&app, index);
        let expected = format!("NIKON Z 6 _DSC{}", 8330 + index);
        assert_eq!(fields.description.as_deref(), Some(expected.as_str()));
        assert_eq!(fields.city.as_deref(), Some("Leipzig"));
    }
    assert_eq!(fields_of(&app, 3), untouched);
    assert!(app.shows_text("Applied 1 field to 3 photos"));
    assert!(matches!(app.state().overlay.top, Overlay::None));
    app.click_text("Undo");
    assert!((0..3).all(|index| fields_of(&app, index) == untouched));
    assert_eq!(
        app.state().metadata_tools.active_template_file,
        Some(template)
    );
}

const MIXED_MODES_TEMPLATE: &str = r#"
rating = 4

[[entry]]
field = "city"
mode = "fill-empty"
value = "Leipzig"

[[entry]]
field = "headline"
mode = "replace"
value = "Cup final"

[[entry]]
field = "keywords"
mode = "append"
value = ["football"]
"#;

fn two_photos_one_already_captioned(app: &mut Harness) {
    app.click("c1");
    set_headline_and_city(app, 1, "Warm-up", "Bonn");
    app.click("c0");
    let (blank, captioned) = (
        app.state().photos.records()[0].id,
        app.state().photos.records()[1].id,
    );
    app.runtime.update(move |state, _| {
        let fields = state.metadata.unsaved_fields_mut(blank).unwrap();
        (fields.city, fields.keywords) = (None, Vec::new());
        let fields = state.metadata.unsaved_fields_mut(captioned).unwrap();
        fields.keywords = vec!["training".to_owned()];
    });
    app.click_holding("c1", shift());
}

fn assert_every_field_was_applied_in_its_own_mode(app: &Harness) {
    let (blank, captioned) = (fields_of(app, 0), fields_of(app, 1));
    assert_eq!(blank.city.as_deref(), Some("Leipzig"));
    assert_eq!(captioned.city.as_deref(), Some("Bonn"));
    assert_eq!(blank.headline.as_deref(), Some("Cup final"));
    assert_eq!(captioned.headline.as_deref(), Some("Cup final"));
    assert_eq!(captioned.keywords, ["training", "football"]);
    assert!((0..2).all(|index| app.state().photos.records()[index].rating.stars() == 4));
}

#[test]
fn the_picker_applies_every_field_in_the_mode_the_template_gives_it() {
    let mut app = synthetic(5);
    saved_template(&app, "mixed.toml", MIXED_MODES_TEMPLATE);
    two_photos_one_already_captioned(&mut app);

    app.command_key('t');
    app.click("template0");

    assert_every_field_was_applied_in_its_own_mode(&app);
}

#[test]
fn apply_the_shortcut_and_the_menu_follow_the_modes_of_the_template() {
    for apply in [
        (|app: &mut Harness| app.click("apply-template")) as fn(&mut Harness),
        |app| app.command_key('t'),
        |app| {
            open_menu_on(app, 0);
            app.click("menu-apply-template");
        },
    ] {
        let mut app = synthetic(5);
        let template = saved_template(&app, "mixed.toml", MIXED_MODES_TEMPLATE);
        make_template_active(&mut app, &template);
        two_photos_one_already_captioned(&mut app);

        apply(&mut app);

        assert_every_field_was_applied_in_its_own_mode(&app);
    }
}

#[test]
fn the_template_picker_offers_no_mode_of_its_own() {
    let mut app = synthetic(5);
    saved_template(&app, "match.toml", MATCH_TEMPLATE);

    app.command_key('t');

    assert!(app.shows("template-picker"));
    assert!(!app.shows("apply-mode"));
    assert!(!app.shows_text("Fill empty") && !app.shows_text("Replace"));
}

#[test]
fn a_mode_left_in_the_settings_file_is_ignored_and_not_written_back() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("settings.toml"),
        "apply_mode = \"fill_empty\"\n",
    )
    .unwrap();
    let mut app = synthetic_with_config(5, config);
    assert!(!app.shows("toast"));
    saved_template(&app, "match.toml", CHEMNITZ_TEMPLATE);
    set_headline_and_city(&mut app, 0, "Warm-up", "Bonn");

    app.command_key('t');
    app.click("template0");

    assert_eq!(city_in(&app, 0).as_deref(), Some("Chemnitz"));
    app.runtime.update(|state, _| state.toggle_auto_advance());
    assert!(app.saved_settings().contains("auto_advance = true"));
    assert!(!app.saved_settings().contains("apply_mode"));
}

#[test]
fn a_photo_mechanic_xmp_template_replaces_every_field_it_sets_and_leaves_the_rest() {
    let mut app = synthetic(5);
    let from_photo_mechanic = photorig_meta::packet_for(&PhotoMetadata {
        fields: MetadataFields {
            city: Some("Dresden".into()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    });
    saved_template(&app, "pm.XMP", &from_photo_mechanic);
    set_headline_and_city(&mut app, 0, "Warm-up", "Bonn");

    app.command_key('t');
    app.click("template0");

    assert_eq!(city_in(&app, 0).as_deref(), Some("Dresden"));
    assert_eq!(fields_of(&app, 0).headline.as_deref(), Some("Warm-up"));
}

#[test]
fn the_picker_opens_from_the_key_and_the_button_closes_on_escape_and_remembers_browsed_templates() {
    let mut app = synthetic(5);
    let elsewhere = tempfile::tempdir().unwrap();
    let browsed = elsewhere.path().join("press.toml");
    std::fs::write(&browsed, MATCH_TEMPLATE).unwrap();

    app.command_key('t');
    assert!(app.shows("template-picker") && app.shows_text("No templates"));
    app.press(Key::Escape);
    assert!(matches!(app.state().overlay.top, Overlay::None));
    app.click("apply-template");
    app.click("template-browse-file");
    app.runtime.resolve_file_dialog(Some(browsed)).unwrap();
    app.settle();
    assert_eq!(city_in(&app, 0).as_deref(), Some("Leipzig"));

    wait_for_the_notice_to_leave(&mut app);
    app.click("template-name");
    assert!(app.shows_text("press") && app.shows_text("Recent"));
}

fn make_template_active(app: &mut Harness, template: &std::path::Path) {
    let template = template.to_owned();
    app.runtime
        .update(move |state, _| state.set_metadata_template(Some(template)));
}

pub(super) fn wait_for_the_notice_to_leave(app: &mut Harness) {
    for _ in 0..8 {
        app.runtime.frame(1.0);
    }
}

fn untouched_cities(app: &Harness) -> Vec<Option<String>> {
    (0..3).map(|index| city_in(app, index)).collect()
}

#[test]
fn a_long_template_name_is_cut_before_the_action_icons_at_the_narrowest_panel() {
    let mut app = synthetic(3);
    let icons = [
        "copy-metadata",
        "copy-fields",
        "paste-metadata",
        "previous-metadata",
    ];
    let widths_before = icons.map(|key| rect_of(&app, key)[2]);
    let long = saved_template(
        &app,
        "saturday-bundesliga-away-match-agency-credit.toml",
        MATCH_TEMPLATE,
    );

    app.runtime.update(|state, _| {
        state.window.panels.set_length(PanelEdge::Metadata, 0.0);
    });
    make_template_active(&mut app, &long);
    app.settle();

    let [panel_left, _, panel_width, _] = rect_of(&app, "inspector");
    assert_eq!(panel_width, *PanelEdge::Metadata.lengths().start());
    assert_eq!(icons.map(|key| rect_of(&app, key)[2]), widths_before);
    let [left, _, width, _] = rect_of(&app, "previous-metadata");
    assert!(left + width <= panel_left + panel_width);
    assert!(
        rect_of(&app, "apply-template")[0] + rect_of(&app, "apply-template")[2]
            <= rect_of(&app, "copy-metadata")[0]
    );
    for name in ["Copy", "Copy fields", "Paste", "Previous"] {
        app.labelled("button", name);
    }
    let over_the_cut_name = app.position("template-name");
    assert_eq!(
        tooltip_over(&mut app, over_the_cut_name).as_deref(),
        Some("saturday-bundesliga-away-match-agency-credit")
    );
}

#[test]
fn clicking_the_template_name_opens_the_picker_and_choosing_changes_no_photo() {
    let mut app = synthetic(5);
    let first = saved_template(&app, "a-first.toml", CHEMNITZ_TEMPLATE);
    let second = saved_template(&app, "b-second.toml", CHEMNITZ_TEMPLATE);
    make_template_active(&mut app, &first);
    select_first_three(&mut app);
    let before = untouched_cities(&app);

    app.click("template-name");
    assert!(matches!(app.state().overlay.top, Overlay::TemplatePicker));
    assert!(app.shows_text("Choose template"));
    app.click("template1");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(
        app.state().metadata_tools.active_template_file,
        Some(second)
    );
    assert_eq!(untouched_cities(&app), before);
    assert!(!app.shows_text("Applied 1 field to 3 photos"));
}

#[test]
fn apply_and_the_shortcut_apply_the_active_template_at_once_as_one_undo_step_each() {
    let mut app = synthetic(5);
    let template = saved_template(&app, "match.toml", CHEMNITZ_TEMPLATE);
    make_template_active(&mut app, &template);
    select_first_three(&mut app);
    let before = untouched_cities(&app);

    app.click("apply-template");
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(
        untouched_cities(&app)
            .iter()
            .all(|city| city.as_deref() == Some("Chemnitz"))
    );
    assert!(app.shows_text("Applied 1 field to 3 photos"));
    app.click_text("Undo");
    assert_eq!(untouched_cities(&app), before);

    app.command_key('t');
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(
        untouched_cities(&app)
            .iter()
            .all(|city| city.as_deref() == Some("Chemnitz"))
    );
    app.click_text("Undo");
    assert_eq!(untouched_cities(&app), before);
}

#[test]
fn without_an_active_template_the_row_says_so_and_apply_and_the_shortcut_open_the_picker() {
    let mut app = synthetic(5);
    let template = saved_template(&app, "match.toml", CHEMNITZ_TEMPLATE);
    select_first_three(&mut app);
    let before = untouched_cities(&app);
    assert!(app.shows_text("No template"));

    app.click("apply-template");
    assert!(matches!(app.state().overlay.top, Overlay::TemplatePicker));
    assert!(app.shows_text("Apply template"));
    assert_eq!(untouched_cities(&app), before);
    app.press(Key::Escape);
    app.command_key('t');
    assert!(matches!(app.state().overlay.top, Overlay::TemplatePicker));

    app.click("template0");
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(
        untouched_cities(&app)
            .iter()
            .all(|city| city.as_deref() == Some("Chemnitz"))
    );
    assert_eq!(
        app.state().metadata_tools.active_template_file,
        Some(template)
    );
}

#[test]
fn the_right_click_menu_applies_the_active_template_without_a_dialog() {
    let mut app = synthetic(5);
    let template = saved_template(&app, "match.toml", CHEMNITZ_TEMPLATE);
    make_template_active(&mut app, &template);

    open_menu_on(&mut app, 0);
    assert!(app.shows_text("Apply template") && !app.shows_text("Apply template…"));
    app.click("menu-apply-template");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(city_in(&app, 0).as_deref(), Some("Chemnitz"));
}

#[test]
fn the_sidebar_and_the_ingest_sheet_share_one_active_template() {
    let mut app = synthetic(5);
    let from_ingest = saved_template(&app, "a-ingest.toml", CHEMNITZ_TEMPLATE);
    let from_sidebar = saved_template(&app, "b-sidebar.toml", CHEMNITZ_TEMPLATE);

    let chosen = from_ingest.clone();
    app.runtime.update(move |state, _| {
        state.set_ingest_path(crate::state::IngestPath::Template, Some(chosen))
    });
    app.settle();
    assert!(app.shows_text("a-ingest"));
    assert_eq!(
        app.state().metadata_tools.active_template_file,
        Some(from_ingest)
    );

    app.click("template-name");
    app.click("template1");
    assert!(app.shows_text("b-sidebar"));
    let state = app.state();
    let applied = (state.ingest.options)
        .template_to_apply(state.metadata_tools.active_template_file.as_deref());
    assert_eq!(applied, Some(from_sidebar.as_path()));
}

#[test]
fn a_template_that_has_its_own_name_shows_it_instead_of_the_file_name() {
    let mut app = synthetic(5);
    let named = saved_template(
        &app,
        "match-day.toml",
        &format!("name = \"Degerfors match\"\n{CHEMNITZ_TEMPLATE}"),
    );

    app.runtime
        .update(move |state, _| state.set_metadata_template(Some(named)));
    app.settle();

    assert!(app.shows_text("Degerfors match"));
    assert!(!app.shows_text("match-day.toml") && !app.shows_text("match-day"));
}

#[test]
fn a_template_that_cannot_be_read_changes_nothing_and_says_so() {
    let mut app = synthetic(5);
    saved_template(&app, "broken.toml", "this is [not a template");
    let before = fields_of(&app, 0);

    app.command_key('t');
    app.click("template0");

    assert_eq!(fields_of(&app, 0), before);
    assert!(app.shows_text("Unreadable template"));
    assert_eq!(app.state().metadata_tools.active_template_file, None);
}

fn open_menu_on(app: &mut Harness, index: usize) {
    app.runtime.update(move |state, transaction| {
        state.open_photo_menu(
            index,
            rune::PointerPress { x: 420.0, y: 150.0 },
            transaction,
        );
    });
    app.settle();
}

#[test]
fn the_right_click_menu_uses_the_checked_fields_and_offers_templates() {
    let mut app = synthetic(5);
    app.click("c1");
    set_headline_and_city(&mut app, 1, "Elsewhere", "Bonn");
    app.click("c0");
    set_headline_and_city(&mut app, 0, "Copied", "Leipzig");
    app.runtime.update(|state, _| {
        state.set_copy_fields(crate::settings::CopyFields::none());
        state.toggle_copy_field(photorig_meta::FieldName::Headline);
    });

    open_menu_on(&mut app, 0);
    app.click("menu-copy-metadata");
    open_menu_on(&mut app, 1);
    app.click("menu-paste-metadata");

    let pasted = fields_of(&app, 1);
    assert_eq!(pasted.headline.as_deref(), Some("Copied"));
    assert_eq!(pasted.city.as_deref(), Some("Bonn"));
    open_menu_on(&mut app, 1);
    app.click("menu-apply-template");
    assert!(matches!(app.state().overlay.top, Overlay::TemplatePicker));
}

pub(super) const AGENCY_TEMPLATE: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/"
    xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/"
    xmlns:photomechanic="http://ns.camerabits.com/photomechanic/1.0/"
    photoshop:City="Degerfors"
    xmp:Rating="4"
    xmp:Label="Red"
    photomechanic:Tagged="True"
    photomechanic:RatingApply="True"
    photomechanic:ColorClassApply="True"
    photomechanic:TagApply="False">
   <Iptc4xmpCore:CreatorContactInfo Iptc4xmpCore:CiEmailWork="agency@example.com"/>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#;

fn saved_on_disk(app: &mut Harness, folder: &TempDir, name: &str) -> PhotoMetadata {
    app.runtime.update(|state, _| state.save_before_closing());
    read_photo_metadata(&folder.path().join(name)).unwrap()
}

#[test]
fn a_template_brings_its_contact_info_and_allowed_marks_and_one_undo_takes_everything_back() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    saved_template(&app, "agency.xmp", AGENCY_TEMPLATE);
    app.click("c1");
    app.click_holding("c2", shift());

    app.command_key('t');
    app.click("template0");

    assert_eq!(app.selected().len(), 2);
    for index in app.selected() {
        let record = &app.state().photos.records()[index];
        assert_eq!(record.rating, photorig_core::Rating::new(4).unwrap());
        assert_eq!(record.label, Some(photorig_core::ColorLabel::Red));
        assert!(!record.tagged);
    }
    let applied = app.state().photos.records()[app.selected()[0]].path.clone();
    let name = applied.file_name().unwrap().to_string_lossy().into_owned();
    let on_disk = saved_on_disk(&mut app, &folder, &name);
    assert_eq!(
        on_disk.fields.creator_email.as_deref(),
        Some("agency@example.com")
    );
    assert_eq!(on_disk.rating, photorig_core::Rating::new(4).unwrap());
    assert_eq!(on_disk.fields.city.as_deref(), Some("Degerfors"));

    app.click_text("Undo");

    for index in app.selected() {
        let record = &app.state().photos.records()[index];
        assert_eq!(
            (record.rating, record.label),
            (photorig_core::Rating::default(), None)
        );
    }
    let restored = saved_on_disk(&mut app, &folder, &name);
    assert_eq!(restored.fields.creator_email, None);
    assert_eq!(restored.rating, photorig_core::Rating::default());
    assert_eq!(restored.fields.city, None);
}

#[test]
fn a_new_group_opens_takes_typing_and_a_choice_and_saves_them() {
    let folder = photo_folder(PHOTOS);
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let config = tempfile::tempdir().unwrap();
    let mut app = launch_in_a_window(options, config, (SIZE.0, 1600.0));
    app.wait_for_the_capture_facts();
    app.wait_for_the_current_fields();

    app.click("group-Rights");
    app.click("field-web_statement");
    app.type_text("https://example.com/rights");
    app.click("source-type-trigger");
    app.click_text("Digital capture");
    app.settle();

    let name = app.state().photos.image_name(app.state().browsing.cursor());
    let fields = saved(&mut app, &folder, &name).fields;
    assert_eq!(
        fields.web_statement.as_deref(),
        Some("https://example.com/rights")
    );
    assert_eq!(
        fields.digital_source_type.as_deref(),
        Some("http://cv.iptc.org/newscodes/digitalsourcetype/digitalCapture")
    );
}
