use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use photorig_core::MetadataFields;
use photorig_meta::{MetadataChange, PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::Key;
use tempfile::TempDir;

use super::*;
use crate::metadata::{EditedPhotos, MetadataStore, ReadMetadata};
use crate::state::Overlay;

const PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:09"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:05"),
];

fn folder_with(fields: &[(&str, MetadataFields)]) -> TempDir {
    let folder = photo_folder(PHOTOS);
    for (name, fields) in fields {
        let metadata = PhotoMetadata {
            fields: fields.clone(),
            ..PhotoMetadata::default()
        };
        write_photo_metadata(&folder.path().join(name), &metadata).unwrap();
    }
    folder
}

fn captioned(caption: &str) -> MetadataFields {
    MetadataFields {
        description: Some(caption.to_owned()),
        ..MetadataFields::default()
    }
}

fn three_captions() -> TempDir {
    folder_with(&[
        ("b.jpg", captioned("Supporters including Jane Doh pose")),
        ("c.jpg", captioned("Doh! Jane Doh again")),
        ("a.jpg", captioned("Nobody here")),
    ])
}

fn select_by_name(app: &mut Harness, names: &[&str]) {
    let indices = names
        .iter()
        .map(|name| {
            app.state()
                .photos
                .records()
                .iter()
                .position(|record| record.path.ends_with(name))
                .unwrap()
        })
        .collect();
    app.runtime.state.select_several(indices);
}

fn open_find(app: &mut Harness) {
    app.command_key('h');
    app.wait_until("the photos find reads", |state| !state.find_is_reading());
}

fn find(app: &mut Harness, wanted: &str) {
    open_find(app);
    app.type_text(wanted);
}

fn replace_with(app: &mut Harness, replacement: &str) {
    app.click("replace-text");
    app.type_text(replacement);
}

fn scope_line(app: &Harness) -> String {
    app.state().find_overview().scope_line
}

fn captions_on_disk(app: &mut Harness, folder: &TempDir) -> Vec<String> {
    app.runtime.state.metadata.wait_for_saves();
    ["a.jpg", "b.jpg", "c.jpg"]
        .iter()
        .map(|name| {
            read_photo_metadata(&folder.path().join(name))
                .unwrap()
                .fields
                .description
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn the_shortcut_opens_the_dialog_and_escape_closes_it() {
    let folder = three_captions();
    let mut app = open(&folder);

    open_find(&mut app);
    assert!(matches!(app.state().overlay.top, Overlay::FindReplace(_)));
    assert!(app.shows("find-sheet"));
    app.press(Key::Escape);

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn a_reopened_find_dialog_starts_from_empty_fields() {
    let folder = three_captions();
    let mut app = open(&folder);
    find(&mut app, "Doh");
    replace_with(&mut app, "Doe");

    app.press(Key::Escape);

    let typed = |app: &mut Harness| {
        let mut texts = (None, None);
        app.runtime.update(|state, _| {
            texts = (
                state.find_text_mut().map(|find| find.text.clone()),
                state
                    .replacement_text_mut()
                    .map(|replacement| replacement.text.clone()),
            );
        });
        texts
    };
    assert_eq!(typed(&mut app), (None, None));

    open_find(&mut app);

    assert_eq!(typed(&mut app), (Some(String::new()), Some(String::new())));
    assert_eq!(scope_line(&app), "Whole folder");
    assert!(app.is_disabled("find-next"));
    assert!(app.is_disabled("find-replace"));
    assert!(app.is_disabled("find-replace-all"));
}

#[test]
fn with_one_photo_selected_it_works_on_the_whole_folder() {
    let folder = three_captions();
    let mut app = open(&folder);

    find(&mut app, "doh");

    assert_eq!(app.selected().len(), 1);
    assert_eq!(scope_line(&app), "Whole folder · 3 matches in 2 photos");
    assert!(app.shows_text("Whole folder · 3 matches in 2 photos"));
}

#[test]
fn with_nothing_selected_it_works_on_the_whole_folder() {
    let folder = three_captions();
    let mut app = open(&folder);
    app.command_key('d');

    find(&mut app, "doh");

    assert_eq!(scope_line(&app), "Whole folder · 3 matches in 2 photos");
}

#[test]
fn with_several_photos_selected_it_works_on_those_only() {
    let folder = three_captions();
    let mut app = open(&folder);
    select_by_name(&mut app, &["b.jpg", "c.jpg"]);

    find(&mut app, "doh");

    assert_eq!(app.selected().len(), 2);
    assert_eq!(
        scope_line(&app),
        "2 selected photos · 3 matches in 2 photos"
    );
}

#[test]
fn the_caption_is_searched_by_default_and_the_headline_and_keywords_on_request() {
    let folder = folder_with(&[(
        "b.jpg",
        MetadataFields {
            description: Some("Jane in the caption".into()),
            headline: Some("Jane in the headline".into()),
            keywords: vec!["Jane".into(), "derby".into()],
            city: Some("Jane City".into()),
            ..MetadataFields::default()
        },
    )]);
    let mut app = open(&folder);
    find(&mut app, "jane");
    let line_after_choosing = |app: &mut Harness, choice: &str| {
        app.click_view(choice);
        scope_line(app)
    };

    assert_eq!(scope_line(&app), "Whole folder · 1 match in 1 photo");
    assert_eq!(
        line_after_choosing(&mut app, "Headline"),
        "Whole folder · 1 match in 1 photo"
    );
    assert_eq!(
        line_after_choosing(&mut app, "Keywords"),
        "Whole folder · 1 match in 1 photo"
    );
    assert_eq!(
        line_after_choosing(&mut app, "All text fields"),
        "Whole folder · 4 matches in 1 photo"
    );
}

#[test]
fn match_case_and_whole_word_narrow_the_matches() {
    let folder = folder_with(&[("b.jpg", captioned("Doe, doe and Doey"))]);
    let mut app = open(&folder);
    find(&mut app, "doe");
    assert_eq!(scope_line(&app), "Whole folder · 3 matches in 1 photo");

    app.click("find-match-case");
    assert_eq!(scope_line(&app), "Whole folder · 1 match in 1 photo");
    app.click("find-match-case");
    app.click("find-whole-word");

    assert_eq!(scope_line(&app), "Whole folder · 2 matches in 1 photo");
}

#[test]
fn the_current_match_shows_the_file_the_found_text_and_the_replacement() {
    let folder = three_captions();
    let mut app = open(&folder);
    find(&mut app, "Doh");
    replace_with(&mut app, "Doe");

    let preview = app.state().find_overview().preview.unwrap();

    assert_eq!(preview.file_name, "b.jpg");
    assert_eq!((preview.number, preview.total), (1, 3));
    assert_eq!(&preview.found.text[preview.found.highlight.clone()], "Doh");
    assert_eq!(
        &preview.replaced.text[preview.replaced.highlight.clone()],
        "Doe"
    );
    assert!(app.shows_text("b.jpg"));
    assert!(app.shows_text("· match 1 of 3"));
}

#[test]
fn find_next_steps_across_photos_wraps_and_leaves_the_selection_alone() {
    let folder = three_captions();
    let mut app = open(&folder);
    app.command_key('a');
    find(&mut app, "doh");
    let selected_before = app.selected();
    let cursor_after = |app: &mut Harness| {
        app.press(Key::Enter);
        app.state().photos.image_name(app.state().browsing.cursor())
    };

    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "b.jpg"
    );
    assert_eq!(cursor_after(&mut app), "c.jpg");
    assert_eq!(cursor_after(&mut app), "c.jpg");
    assert_eq!(cursor_after(&mut app), "b.jpg");

    assert_eq!(app.selected(), selected_before);
    assert!(matches!(app.state().overlay.top, Overlay::FindReplace(_)));
}

#[test]
fn the_find_next_button_moves_the_metadata_panel_to_the_photo() {
    let folder = three_captions();
    let mut app = open(&folder);
    find(&mut app, "again");

    app.click("find-next");

    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "c.jpg"
    );
    app.wait_for_the_current_fields();
    assert_eq!(
        app.state()
            .current_fields()
            .and_then(|fields| fields.description.clone())
            .as_deref(),
        Some("Doh! Jane Doh again")
    );
}

#[test]
fn replace_changes_the_current_match_and_steps_to_the_next() {
    let folder = three_captions();
    let mut app = open(&folder);
    find(&mut app, "Doh");
    replace_with(&mut app, "Doe");

    app.click("find-replace");

    assert_eq!(
        captions_on_disk(&mut app, &folder),
        [
            "Nobody here",
            "Supporters including Jane Doe pose",
            "Doh! Jane Doh again"
        ]
    );
    let preview = app.state().find_overview().preview.unwrap();
    assert_eq!(
        (preview.file_name.as_str(), preview.number, preview.total),
        ("c.jpg", 1, 2)
    );
    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "c.jpg"
    );
}

#[test]
fn replacing_text_with_text_that_contains_the_search_does_not_loop() {
    let folder = folder_with(&[("b.jpg", captioned("Doh Doh"))]);
    let mut app = open(&folder);
    find(&mut app, "Doh");
    replace_with(&mut app, "Doh!");

    app.click("find-replace");
    app.click("find-replace");

    assert_eq!(captions_on_disk(&mut app, &folder)[1], "Doh! Doh!");
    assert!(app.shows_text("Whole folder · 2 matches in 1 photo"));
}

#[test]
fn replace_all_changes_every_match_in_scope_as_one_undo_step() {
    let folder = three_captions();
    let mut app = open(&folder);
    find(&mut app, "Doh");
    replace_with(&mut app, "Doe");

    app.click("find-replace-all");

    assert_eq!(
        captions_on_disk(&mut app, &folder),
        [
            "Nobody here",
            "Supporters including Jane Doe pose",
            "Doe! Jane Doe again"
        ]
    );
    assert!(app.shows_text("Replaced 3 in 2 photos"));
    app.click_text("Undo");
    assert_eq!(
        captions_on_disk(&mut app, &folder),
        [
            "Nobody here",
            "Supporters including Jane Doh pose",
            "Doh! Jane Doh again"
        ]
    );
}

#[test]
fn replace_all_leaves_photos_outside_the_selected_scope_alone() {
    let folder = three_captions();
    let mut app = open(&folder);
    select_by_name(&mut app, &["b.jpg", "a.jpg"]);
    find(&mut app, "Doh");
    replace_with(&mut app, "Doe");

    app.click("find-replace-all");

    assert_eq!(
        captions_on_disk(&mut app, &folder),
        [
            "Nobody here",
            "Supporters including Jane Doe pose",
            "Doh! Jane Doh again"
        ]
    );
    assert!(app.shows_text("Replaced 1 in 1 photo"));
}

#[test]
fn a_keyword_that_becomes_empty_is_removed() {
    let folder = folder_with(&[(
        "b.jpg",
        MetadataFields {
            keywords: vec!["derby".into(), "team".into(), "derby day".into()],
            ..MetadataFields::default()
        },
    )]);
    let mut app = open(&folder);
    find(&mut app, "derby");
    app.click_view("Keywords");

    app.click("find-replace-all");

    app.runtime.state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&folder.path().join("b.jpg")).unwrap();
    assert_eq!(saved.fields.keywords, ["team", "day"]);
}

#[test]
fn replace_edits_a_keyword_and_steps_to_the_next_one() {
    let folder = folder_with(&[(
        "b.jpg",
        MetadataFields {
            keywords: vec!["Jane".into(), "derby".into(), "Jane Doe".into()],
            ..MetadataFields::default()
        },
    )]);
    let mut app = open(&folder);
    find(&mut app, "jane");
    app.click_view("Keywords");
    replace_with(&mut app, "J.");

    app.click("find-replace");

    let preview = app.state().find_overview().preview.unwrap();
    assert_eq!((preview.number, preview.total), (1, 1));
    assert_eq!(preview.found.text, "Jane Doe");
    app.runtime.state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&folder.path().join("b.jpg")).unwrap();
    assert_eq!(saved.fields.keywords, ["J.", "derby", "Jane Doe"]);
}

#[test]
fn culling_keys_work_while_no_dialog_field_has_focus() {
    let folder = three_captions();
    let mut app = open(&folder);
    find(&mut app, "doh");
    app.click_at(app.position("find-scope"));
    app.runtime.update(|_, transaction| transaction.blur());
    app.settle();

    app.type_text("t");

    assert!(app.state().photos.records()[app.state().browsing.cursor()].tagged);
    assert!(matches!(app.state().overlay.top, Overlay::FindReplace(_)));
}

#[test]
fn the_dialog_does_not_cover_the_metadata_panel() {
    let folder = three_captions();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    open_find(&mut app);

    let [left, _, width, _] = rect_of(&app, "find-sheet");
    let [panel_left, ..] = rect_of(&app, "field-description");

    assert!(left + width < panel_left);
}

#[test]
fn the_shortcut_sheet_lists_the_dialog() {
    let folder = three_captions();
    let mut app = open(&folder);

    app.press(Key::Function(1));

    assert!(app.shows_text("Find and replace"));
}

#[test]
fn a_single_replace_can_be_undone_with_the_undo_key() {
    let folder = three_captions();
    let mut app = open(&folder);
    find(&mut app, "Doh");
    replace_with(&mut app, "Doe");
    app.click("find-replace");
    assert_eq!(
        captions_on_disk(&mut app, &folder)[1],
        "Supporters including Jane Doe pose"
    );
    app.press(Key::Escape);
    app.press(Key::Home);

    app.command_key('z');

    assert_eq!(
        captions_on_disk(&mut app, &folder)[1],
        "Supporters including Jane Doh pose"
    );
}

fn time_opening_find(
    app: &mut Harness,
    wanted: &str,
) -> (std::time::Duration, std::time::Duration) {
    let started = std::time::Instant::now();
    app.runtime.update(|state, transaction| {
        state.open_find_replace(transaction);
        if let Some(find) = state.find_text_mut() {
            find.text = wanted.to_owned();
        }
        state.find_inputs_changed(transaction);
    });
    let opened = started.elapsed();
    app.runtime.frame(1.0 / 60.0);
    (opened, started.elapsed())
}

#[test]
#[ignore = "a measurement, run with --nocapture"]
fn measures_opening_find_on_2000_photos() {
    let mut synthetic_app = synthetic(2000);
    let (opened, framed) = time_opening_find(&mut synthetic_app, "example");
    println!("synthetic 2000: open {opened:?}, first frame done {framed:?}");

    let folder = tempfile::tempdir().unwrap();
    for number in 0..2000 {
        let path = folder.path().join(format!("p{number:04}.jpg"));
        std::fs::write(
            &path,
            jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
        )
        .unwrap();
        let metadata = PhotoMetadata {
            fields: captioned(&format!("Supporters of FC Example, photo {number}")),
            ..PhotoMetadata::default()
        };
        write_photo_metadata(&path, &metadata).unwrap();
    }
    let mut disk_app = launch(crate::options::Options {
        folder: Some(folder.path().to_owned()),
        ..crate::options::Options::default()
    });
    let (opened, framed) = time_opening_find(&mut disk_app, "example");
    println!("2000 on disk: open {opened:?}, first frame done {framed:?}");
    let started = std::time::Instant::now();
    disk_app.wait_until("every match", |state| {
        state.find_overview().scope_line == "Whole folder · 2000 matches in 2000 photos"
    });
    println!("2000 on disk: every count in {:?}", started.elapsed());
}

#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn wait_until_open(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }
}

struct GatedStore {
    fields_of_every_photo: MetadataFields,
    background_gate: Arc<Gate>,
    reads_on_the_ui_thread: Arc<AtomicUsize>,
}

impl MetadataStore for GatedStore {
    fn load(&self, _: &Path) -> photorig_meta::Result<PhotoMetadata> {
        self.reads_on_the_ui_thread.fetch_add(1, Ordering::SeqCst);
        Ok(PhotoMetadata {
            fields: self.fields_of_every_photo.clone(),
            ..PhotoMetadata::default()
        })
    }

    fn save(&mut self, _: &Path, _: MetadataChange) {}

    fn background_reader(&self) -> ReadMetadata {
        let gate = self.background_gate.clone();
        let fields = self.fields_of_every_photo.clone();
        Box::new(move |_| {
            gate.wait_until_open();
            Ok(PhotoMetadata {
                fields: fields.clone(),
                ..PhotoMetadata::default()
            })
        })
    }
}

#[test]
fn find_opens_on_2000_photos_without_reading_them_on_the_ui_thread_and_the_counts_arrive() {
    let mut app = synthetic(2000);
    let background_gate = Arc::new(Gate::default());
    let reads_on_the_ui_thread = Arc::new(AtomicUsize::new(0));
    app.runtime.state.metadata = EditedPhotos::new(GatedStore {
        fields_of_every_photo: captioned("Jane Doh"),
        background_gate: background_gate.clone(),
        reads_on_the_ui_thread: reads_on_the_ui_thread.clone(),
    });
    if let Some(waker) = app.state().waker.clone() {
        app.runtime.state.connect_metadata_waker(waker);
    }

    app.command_key('h');
    app.type_text("doh");
    app.settle();

    assert!(matches!(app.state().overlay.top, Overlay::FindReplace(_)));
    assert!(app.shows("find-sheet"));
    assert_eq!(reads_on_the_ui_thread.load(Ordering::SeqCst), 0);
    assert_eq!(scope_line(&app), "Whole folder · No matches · reading");
    background_gate.open();
    app.wait_until("every count", |state| {
        state.find_overview().scope_line == "Whole folder · 2000 matches in 2000 photos"
    });
}
