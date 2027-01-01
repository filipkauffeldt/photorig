use photorig_core::MetadataFields;
use photorig_meta::{PhotoMetadata, write_photo_metadata};
use rune::Key;
use tempfile::TempDir;

use super::saved_filters::{click_in_display_settings, open_display_tab};
use super::undo_marks::undo;
use super::*;
use crate::shooting_info::tests::jpeg_shot_with;
use crate::state::RangeBound;

const WIDE_LENS: &str = "NIKKOR Z 24-70mm f/2.8 S";
const LONG_LENS: &str = "NIKKOR Z 70-200mm f/2.8 VR S";

fn shot_folder() -> TempDir {
    let folder = photo_folder(&[("d.jpg", "NIKON Z 6", "2026:12:01 15:00:00")]);
    for (name, lens, iso, taken) in [
        ("a.jpg", WIDE_LENS, 100, "2026:12:01 14:00:00"),
        ("b.jpg", LONG_LENS, 1600, "2026:12:01 14:30:59"),
        ("c.jpg", LONG_LENS, 6400, "2026:12:01 14:31:00"),
    ] {
        let photo = jpeg_shot_with(lens, iso, taken);
        std::fs::write(folder.path().join(name), photo).unwrap();
    }
    folder
}

fn caption_on_disk(folder: &TempDir, name: &str, caption: &str) {
    let metadata = PhotoMetadata {
        fields: MetadataFields {
            description: Some(caption.to_owned()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&folder.path().join(name), &metadata).unwrap();
}

fn open_more_filters(app: &mut Harness) {
    app.click("detail-filter-button");
}

fn type_bound(app: &mut Harness, field: &str, typed: &str) {
    app.click(field);
    app.command_key('a');
    app.type_text(typed);
}

fn choose_lens(app: &mut Harness, lens: &str) {
    app.click_at(app.labelled("checkbox", lens));
}

fn show_only_captionless(app: &mut Harness) {
    open_more_filters(app);
    app.click("filter-no-caption");
    app.press(Key::Escape);
}

fn captionless_app() -> (TempDir, Harness) {
    let folder = shot_folder();
    caption_on_disk(&folder, "a.jpg", "Fans arrive");
    caption_on_disk(&folder, "c.jpg", "   ");
    let mut app = open(&folder);
    show_only_captionless(&mut app);
    app.wait_until("the captions are read", |state| {
        state.browsing.order().len() == 3
    });
    (folder, app)
}

fn cursor_name(app: &Harness) -> String {
    let state = app.state();
    state.photos.image_name(state.browsing.cursor())
}

#[test]
fn choosing_a_lens_shows_its_photos_and_choosing_it_again_shows_all() {
    let folder = shot_folder();
    let mut app = open(&folder);
    open_more_filters(&mut app);
    assert!(app.shows_text(WIDE_LENS) && app.shows_text(LONG_LENS));

    choose_lens(&mut app, LONG_LENS);
    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg"]);
    assert_eq!(app.state().photos.counts().by_lens[LONG_LENS], 2);
    choose_lens(&mut app, LONG_LENS);

    assert_eq!(app.visible_names().len(), 4);
}

#[test]
fn iso_and_time_typed_in_the_popover_narrow_together_and_hide_photos_without_them() {
    let folder = shot_folder();
    let mut app = open(&folder);
    open_more_filters(&mut app);

    type_bound(&mut app, "filter-iso-from", "100");
    assert_eq!(app.visible_names(), ["a.jpg", "b.jpg", "c.jpg"]);
    type_bound(&mut app, "filter-taken-to", "14:30");
    assert_eq!(app.visible_names(), ["a.jpg", "b.jpg"]);
    type_bound(&mut app, "filter-iso-to", "1600");
    type_bound(&mut app, "filter-taken-from", "14:01");

    assert_eq!(app.visible_names(), ["b.jpg"]);
}

#[test]
fn something_unreadable_typed_as_a_bound_filters_nothing() {
    let folder = shot_folder();
    let mut app = open(&folder);
    open_more_filters(&mut app);

    type_bound(&mut app, "filter-iso-from", "high");
    type_bound(&mut app, "filter-taken-to", "noon");
    assert_eq!(app.visible_names().len(), 4);
    type_bound(&mut app, "filter-iso-to", "1600");

    assert_eq!(app.visible_names(), ["a.jpg", "b.jpg"]);
}

#[test]
fn a_bound_shows_as_wrong_only_once_its_field_is_left() {
    let folder = shot_folder();
    let mut app = open(&folder);
    open_more_filters(&mut app);
    let wrong = |app: &Harness| {
        let inputs = app.state().browsing.range_inputs();
        inputs.shows_as_wrong(RangeBound::TakenFrom)
    };

    type_bound(&mut app, "filter-taken-from", "14");
    assert!(!wrong(&app));
    app.press(Key::Enter);
    assert!(wrong(&app));
    app.click("filter-taken-from");
    app.type_text(":");
    assert!(!wrong(&app));
    app.click("filter-iso-from");
    assert!(wrong(&app));
    app.click("filter-taken-from");
    app.type_text("30");
    app.press(Key::Tab);

    assert!(!wrong(&app));
}

#[test]
fn a_photo_not_read_yet_appears_under_a_bound_once_it_is_read() {
    let folder = shot_folder();
    let mut app = launch(Options::default());
    app.runtime.update(|state, _| state.photos.scan_gate.hold());
    app.command_key('o');
    app.answer_folder_dialog(Some(folder.path()), false);
    app.wait_until("the photos are listed", |state| {
        state.photos.image_count() == 4
    });
    open_more_filters(&mut app);
    type_bound(&mut app, "filter-iso-from", "1000");
    assert!(app.visible_names().is_empty());

    app.runtime
        .update(|state, _| state.photos.scan_gate.release());

    app.wait_until("the photos are read", |state| {
        state.browsing.order().len() == 2
    });
    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg"]);
}

#[test]
fn no_caption_shows_photos_whose_caption_is_empty_or_only_spaces() {
    let (_folder, app) = captionless_app();

    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg", "d.jpg"]);
}

#[test]
fn a_photo_being_captioned_stays_until_its_fields_are_left() {
    let (_folder, mut app) = captionless_app();
    app.command_key('i');
    app.type_text("Kick off");
    assert_eq!(cursor_name(&app), "b.jpg");

    app.press(Key::Tab);
    app.type_text("Cup final");
    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg", "d.jpg"]);
    app.press(Key::Escape);

    assert_eq!(app.visible_names(), ["c.jpg", "d.jpg"]);
    assert_eq!(cursor_name(&app), "c.jpg");
}

#[test]
fn clicking_another_photo_after_typing_a_caption_selects_the_photo_clicked() {
    let (_folder, mut app) = captionless_app();
    app.command_key('i');
    app.type_text("Kick off");

    let (x, y) = app.position("c3");
    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.settle();
    app.runtime.pointer_up(x, y);
    app.settle();

    assert_eq!(app.visible_names(), ["c.jpg", "d.jpg"]);
    assert_eq!(cursor_name(&app), "d.jpg");
}

#[test]
fn undoing_a_caption_brings_the_photo_back_under_the_cursor() {
    let (_folder, mut app) = captionless_app();
    app.command_key('i');
    app.type_text("Kick off");
    app.press(Key::Escape);
    assert_eq!(app.visible_names(), ["c.jpg", "d.jpg"]);

    undo(&mut app);

    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg", "d.jpg"]);
    assert_eq!(cursor_name(&app), "b.jpg");
}

#[test]
fn clear_and_filters_off_take_the_four_filters_with_the_marks() {
    let folder = shot_folder();
    let mut app = open(&folder);
    for clear in ["filter-clear", "the filters off shortcut"] {
        open_more_filters(&mut app);
        type_bound(&mut app, "filter-iso-from", "1000");
        app.press(Key::Escape);
        app.press(Key::Escape);
        assert_eq!(app.visible_names(), ["b.jpg", "c.jpg"]);

        match clear {
            "filter-clear" => app.click(clear),
            _ => app.key_with(Key::Backspace, shift_command()),
        }

        assert_eq!(app.visible_names().len(), 4, "{clear}");
        assert!(app.state().browsing.filter().details.is_unused(), "{clear}");
    }
}

#[test]
fn clear_in_the_popover_empties_the_four_and_leaves_the_marks() {
    let folder = shot_folder();
    let mut app = open(&folder);
    app.right_click("filter-red");
    open_more_filters(&mut app);
    assert!(!app.shows("detail-filter-clear"));
    type_bound(&mut app, "filter-iso-from", "1000");

    app.click("detail-filter-clear");

    assert_eq!(app.visible_names().len(), 4);
    assert!(app.state().browsing.filter().filters_marks());
    assert!(!app.shows_text("1000"));
}

#[test]
fn a_folder_remembers_its_four_filters() {
    let folder = shot_folder();
    caption_on_disk(&folder, "b.jpg", "Fans arrive");
    let mut app = open(&folder);
    open_more_filters(&mut app);
    choose_lens(&mut app, LONG_LENS);
    type_bound(&mut app, "filter-iso-from", "1000");
    type_bound(&mut app, "filter-taken-to", "14:31");
    app.click("filter-no-caption");
    app.press(Key::Escape);
    let chosen = app.state().browsing.filter().details.clone();

    let mut reopened = restart(app);

    reopened.wait_until("the remembered view", |state| {
        state.browsing.order().len() == 1
    });
    assert_eq!(reopened.state().browsing.filter().details, chosen);
    assert_eq!(reopened.visible_names(), ["c.jpg"]);
}

#[test]
fn a_new_saved_filter_takes_the_applied_four_and_its_editor_clears_them() {
    let folder = shot_folder();
    let mut app = open(&folder);
    open_more_filters(&mut app);
    choose_lens(&mut app, LONG_LENS);
    type_bound(&mut app, "filter-iso-to", "1600");
    app.press(Key::Escape);
    app.press(Key::Escape);
    open_display_tab(&mut app);
    click_in_display_settings(&mut app, "filters-switch");
    click_in_display_settings(&mut app, "saved-filter-add");
    click_in_display_settings(&mut app, "saved-filter-name");
    app.type_text("Long, low");
    click_in_display_settings(&mut app, "saved-filter-save");
    assert_eq!(app.state().settings.saved_filters.len(), 1);

    click_in_display_settings(&mut app, "saved-filter-edit0");
    assert!(app.shows_text(&format!("{LONG_LENS}, ISO –1600")));
    click_in_display_settings(&mut app, "saved-filter-details-clear");
    click_in_display_settings(&mut app, "saved-filter-save");

    assert!(app.state().settings.saved_filters[0].details.is_unused());
    assert!(!app.saved_settings().contains("iso_to"));
}

#[test]
fn the_count_beside_a_saved_filter_follows_a_new_caption() {
    let (_folder, mut app) = captionless_app();
    open_display_tab(&mut app);
    click_in_display_settings(&mut app, "filters-switch");
    click_in_display_settings(&mut app, "saved-filter-add");
    click_in_display_settings(&mut app, "saved-filter-name");
    app.type_text("To caption");
    click_in_display_settings(&mut app, "saved-filter-save");
    app.click("close-settings");
    assert_eq!(app.state().photos.counts().by_saved_filter, [3]);
    app.click("detail-filter-button");
    app.click("filter-no-caption");
    app.press(Key::Escape);

    app.command_key('i');
    app.type_text("Kick off");
    app.press(Key::Escape);

    assert_eq!(app.state().photos.counts().by_saved_filter, [2]);
}

#[test]
fn files_written_without_the_four_filters_do_not_mention_them() {
    let folder = shot_folder();
    let mut app = open(&folder);
    app.right_click("filter-red");
    open_display_tab(&mut app);
    click_in_display_settings(&mut app, "filters-switch");
    click_in_display_settings(&mut app, "saved-filter-add");
    click_in_display_settings(&mut app, "saved-filter-name");
    app.type_text("Not red");
    click_in_display_settings(&mut app, "saved-filter-save");
    app.click("close-settings");
    app.runtime.state.save_before_closing();

    let written = written_files(app.config.path());

    assert!(written.contains("Not red"));
    for unused in ["details", "iso_from", "taken_from", "no_caption", "lens ="] {
        assert!(!written.contains(unused), "{unused} is written:\n{written}");
    }
}

fn written_files(directory: &std::path::Path) -> String {
    std::fs::read_dir(directory)
        .unwrap()
        .filter_map(|entry| std::fs::read_to_string(entry.unwrap().path()).ok())
        .collect()
}

#[test]
fn a_folded_header_offers_the_four_filters_in_its_filter_popover_inside_a_short_window() {
    let folder = shot_folder();
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), SHORT_WINDOW);
    app.wait_for_the_capture_facts();
    assert!(!app.shows("detail-filter-button"));

    app.click("filter-button");
    choose_lens(&mut app, LONG_LENS);
    type_bound(&mut app, "filter-iso-from", "2000");

    assert_eq!(app.visible_names(), ["c.jpg"]);
    for key in ["filter-popover", "detail-filters", "filter-no-caption"] {
        assert_inside_window(key, rect_of(&app, key));
    }
}
