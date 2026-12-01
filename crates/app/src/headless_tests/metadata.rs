use cull_core::{MetadataFields, Rating};
use cull_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::{Key, Mods};
use tempfile::TempDir;

use super::*;
use crate::metadata::Field;
use crate::state::SettingsTab;

const PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:09"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:05"),
];

fn captioned_folder(captions: &[(&str, &str)]) -> TempDir {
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

fn saved(app: &mut Harness, folder: &TempDir, name: &str) -> PhotoMetadata {
    app.runtime.state.metadata.wait_for_saves();
    read_photo_metadata(&folder.path().join(name)).unwrap()
}

fn caption(app: &Harness) -> String {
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
        assert_eq!((metadata.rating, metadata.tagged), (Rating(4), true));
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

    assert_eq!(app.state().image_name(app.state().cursor), "c.jpg");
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

    assert_eq!(app.state().image_name(app.state().cursor), "c.jpg");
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
    app.runtime
        .resolve_file_dialog(Some(other.path().to_owned()))
        .unwrap();
    app.wait_until("capture facts", |state| {
        state
            .records
            .iter()
            .all(|record| record.capture_time.is_some())
    });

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
    app.click("close-settings");
    app.command_key('i');
    for character in "=jd=".chars() {
        app.type_text(&character.to_string());
    }

    assert_eq!(app.state().settings_window.tab, SettingsTab::Metadata);
    assert_eq!(caption(&app), "Jane Doe");
    assert!(app.saved_settings().contains("codes.txt"));
}

#[test]
fn a_template_chosen_in_settings_marks_differences_until_it_is_removed() {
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
    assert!(app.shows("differs-headline"));
    app.click("template-clear");

    assert!(!app.shows("differs-headline"));
    assert!(!app.saved_settings().contains("metadata_template"));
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

    assert_eq!(app.state().records[0].rating, Rating(4));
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
    assert_eq!(app.state().records[0].rating, Rating(4));
    let with_five = app
        .state()
        .inspector
        .editor(Field::Description)
        .text
        .text
        .clone();
    assert_eq!(with_five.len(), typed.len() + 1);
}

fn set_headline_and_city(app: &mut Harness, index: usize, headline: &str, city: &str) {
    let photo = app.state().records[index].id;
    let (headline, city) = (headline.to_owned(), city.to_owned());
    app.runtime.update(move |state, _| {
        let fields = state.metadata.unsaved_fields_mut(photo).unwrap();
        fields.headline = Some(headline);
        fields.city = Some(city);
    });
    app.settle();
}

fn fields_of(app: &Harness, index: usize) -> cull_core::MetadataFields {
    let photo = app.state().records[index].id;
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
    assert!(app.state().copied_metadata.is_none());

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
