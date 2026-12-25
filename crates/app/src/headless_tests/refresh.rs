use std::fs::File;
use std::time::{Duration, SystemTime};

use photorig_core::Rating;
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};

use super::*;
use crate::headless_tests::unplugged_folders::rename_once_released;
use crate::state::Filter;

const PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ("e.jpg", "NIKON Z 6", "2026:12:01 10:00:04"),
];

fn add_photo(folder: &TempDir, name: &str, capture_time: &str) {
    std::fs::write(
        folder.path().join(name),
        jpeg_taken_with("NIKON Z 6", capture_time, 1),
    )
    .unwrap();
}

fn rated_by_another_program(stars: u8) -> PhotoMetadata {
    PhotoMetadata {
        rating: Rating::new(stars).unwrap(),
        ..PhotoMetadata::default()
    }
}

fn index_named(app: &Harness, name: &str) -> usize {
    (0..app.state().photos.image_count())
        .find(|&index| {
            app.state().photos.image_name(index) == name
                && !app.state().photos.placeholders().contains(index)
        })
        .unwrap_or_else(|| panic!("no photo {name}"))
}

fn selected_names(app: &Harness) -> Vec<String> {
    app.selected()
        .into_iter()
        .map(|index| app.state().photos.image_name(index))
        .collect()
}

impl Harness {
    fn wait_for_the_refresh(&mut self) {
        self.wait_until("the refresh", |state| !state.refresh.is_running());
        self.wait_for_the_capture_facts();
    }

    fn refresh_with_f5(&mut self) {
        self.press(Key::Function(5));
        self.wait_for_the_refresh();
    }

    fn refresh_with_the_button(&mut self) {
        self.click("refresh-folder");
        self.wait_for_the_refresh();
    }
}

#[test]
fn capture_facts_read_before_a_refresh_found_the_file_changed_are_not_shown() {
    let folder = photo_folder(&PHOTOS[..2]);
    let [changed, unchanged] = ["a.jpg", "b.jpg"].map(|name| folder.path().join(name));
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    let unchanged_file = File::options().write(true).open(unchanged).unwrap();
    unchanged_file.set_modified(an_hour_ago).unwrap();
    let elsewhere = photo_folder(&PHOTOS[2..]);
    let mut app = open(&elsewhere);
    let scanned_before = app.state().facts_gate.arrivals();
    app.runtime.update(|state, transaction| {
        state.facts_gate.hold_after(1);
        state.open_folder(folder.path(), transaction);
    });
    app.wait_until("one file read and the next one held", |state| {
        state.facts_gate.arrivals() == scanned_before + 2
    });

    let saved_over = jpeg_taken_with("NIKON D750", "2026:12:02 11:00:00", 1);
    std::fs::write(&changed, &saved_over).unwrap();
    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| !state.refresh.is_running());
    app.runtime.update(|state, _| state.facts_gate.release());
    app.wait_until("every capture fact", |state| {
        state.photos.has_read_every_capture_fact()
    });

    let records = app.state().photos.records();
    assert_eq!(records[0].camera.model.as_deref(), Some("NIKON D750"));
    let taken = records[0].capture_time.map(|time| time.to_string());
    assert_eq!(taken.as_deref(), Some("2026-12-02 11:00:00"));
    assert_eq!(records[0].file_size, saved_over.len() as u64);
    assert!(records[1].capture_time.is_some());
}

#[test]
fn f5_shows_a_file_added_to_the_folder_in_its_sorted_place() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);

    add_photo(&folder, "d.jpg", "2026:12:01 10:00:03");
    app.refresh_with_f5();

    assert_eq!(
        app.visible_names(),
        ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]
    );
    assert_eq!(app.state().photos.photo_count(), 5);
}

#[test]
fn a_file_added_by_refreshing_gets_its_capture_facts_and_a_thumbnail() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);

    add_photo(&folder, "0.jpg", "2026:12:01 09:00:00");
    app.refresh_with_f5();

    let added = index_named(&app, "0.jpg");
    assert_eq!(app.state().browsing.order().first(), Some(added));
    assert!(app.state().photos.records()[added].capture_time.is_some());
    assert!(app.shows(&format!("c{added}")));
}

#[test]
fn f5_drops_a_file_deleted_from_the_folder() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);

    std::fs::remove_file(folder.path().join("b.jpg")).unwrap();
    app.refresh_with_f5();

    assert_eq!(app.visible_names(), ["a.jpg", "c.jpg", "e.jpg"]);
    assert_eq!(app.state().photos.photo_count(), 3);
}

#[test]
fn f5_reads_a_rating_that_another_program_wrote_to_the_photo() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    let photo = index_named(&app, "b.jpg");
    assert_eq!(
        app.state().photos.records()[photo].rating,
        Rating::default()
    );

    write_photo_metadata(&folder.path().join("b.jpg"), &rated_by_another_program(4)).unwrap();
    app.refresh_with_f5();

    assert_eq!(
        app.state().photos.records()[photo].rating,
        Rating::new(4).unwrap()
    );
}

#[test]
fn f5_reads_a_sidecar_that_another_program_changed_beside_a_raw_file() {
    let folder = tempfile::tempdir().unwrap();
    let raw = folder.path().join("a.NEF");
    std::fs::write(&raw, b"not a real raw").unwrap();
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });

    write_photo_metadata(&raw, &rated_by_another_program(2)).unwrap();
    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| !state.refresh.is_running());

    assert_eq!(
        app.state().photos.records()[0].rating,
        Rating::new(2).unwrap()
    );
}

fn caption_saved_beside(folder: &TempDir, name: &str) -> Option<String> {
    read_photo_metadata(&folder.path().join(name))
        .unwrap_or_default()
        .fields
        .description
}

#[test]
fn undo_after_a_refresh_took_back_the_edited_photo_restores_it_and_its_sidecar() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.command_key('i');
    app.type_text("Fans arrive");
    app.press(Key::Escape);
    app.click("c1");
    app.runtime.state.metadata.wait_for_saves();
    app.refresh_with_f5();
    assert!(
        !app.state()
            .metadata
            .is_open(app.state().photos.records()[0].id)
    );

    app.command_key('z');

    assert_eq!(super::undo_marks::caption_of(&app, 0), "");
    app.runtime.state.metadata.wait_for_saves();
    assert_eq!(caption_saved_beside(&folder, "a.jpg"), None);
}

#[test]
fn f5_reads_a_file_that_was_replaced_by_another_program() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);

    add_photo(&folder, "a.jpg", "2026:12:01 10:00:09");
    app.refresh_with_f5();

    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg", "e.jpg", "a.jpg"]);
}

#[test]
fn refreshing_keeps_the_selection_the_cursor_and_the_filters() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.click("c1");
    app.click_holding("c3", command());
    app.type_text("t");
    app.click("filter-untagged");
    let before = (
        app.visible_names(),
        selected_names(&app),
        app.state().browsing.cursor(),
        app.state().browsing.filter().clone(),
    );

    add_photo(&folder, "d.jpg", "2026:12:01 10:00:03");
    app.refresh_with_f5();

    let after = (
        app.visible_names(),
        selected_names(&app),
        app.state().browsing.cursor(),
        app.state().browsing.filter().clone(),
    );
    assert_eq!(after, before);
    assert_ne!(after.3, Filter::default());
}

#[test]
fn refreshing_keeps_the_selection_by_photo_when_files_before_it_come_and_go() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.click("c2");

    add_photo(&folder, "0.jpg", "2026:12:01 09:00:00");
    std::fs::remove_file(folder.path().join("a.jpg")).unwrap();
    app.refresh_with_f5();

    assert_eq!(selected_names(&app), ["c.jpg"]);
    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "c.jpg"
    );
}

#[test]
fn the_cursor_of_a_photo_deleted_from_the_folder_moves_to_its_neighbour_on_refresh() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.click("c1");

    std::fs::remove_file(folder.path().join("b.jpg")).unwrap();
    app.refresh_with_f5();

    assert_eq!(selected_names(&app), ["c.jpg"]);
    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "c.jpg"
    );
}

#[test]
fn refreshing_keeps_a_filter_that_shows_what_another_program_marked() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.click("c1");
    app.type_text("t");
    app.click("filter-untagged");
    assert_eq!(app.visible_names(), ["b.jpg"]);

    let tagged_elsewhere = PhotoMetadata {
        tagged: true,
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&folder.path().join("e.jpg"), &tagged_elsewhere).unwrap();
    app.refresh_with_f5();

    assert_eq!(app.visible_names(), ["b.jpg", "e.jpg"]);
    assert_eq!(selected_names(&app), ["b.jpg"]);
}

#[test]
fn a_rating_not_yet_written_to_disk_survives_the_refresh() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.click("c1");
    app.type_text("3");

    app.refresh_with_f5();

    let photo = index_named(&app, "b.jpg");
    assert_eq!(
        app.state().photos.records()[photo].rating,
        Rating::new(3).unwrap()
    );
    let on_disk = read_photo_metadata(&folder.path().join("b.jpg")).unwrap();
    assert_eq!(on_disk.rating, Rating::new(3).unwrap());
}

#[test]
fn the_refresh_button_does_what_f5_does() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);

    add_photo(&folder, "d.jpg", "2026:12:01 10:00:03");
    std::fs::remove_file(folder.path().join("a.jpg")).unwrap();
    write_photo_metadata(&folder.path().join("c.jpg"), &rated_by_another_program(5)).unwrap();
    app.refresh_with_the_button();

    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    let rated = index_named(&app, "c.jpg");
    assert_eq!(
        app.state().photos.records()[rated].rating,
        Rating::new(5).unwrap()
    );
}

#[test]
fn the_refresh_button_is_labelled_and_sits_right_after_the_folder_name() {
    let folder = photo_folder(PHOTOS);
    let app = open(&folder);

    app.labelled("button", "Refresh");
    let [name_left, _, name_width, _] = rect_of(&app, "folder-name");
    let [button_left, ..] = rect_of(&app, "refresh-folder");
    assert!(button_left >= name_left + name_width);
    assert!(button_left - (name_left + name_width) < 40.0);
}

#[test]
fn a_remapped_key_refreshes_the_folder() {
    let keymap = tempfile::tempdir().unwrap();
    let path = keymap.path().join("keymap.toml");
    std::fs::write(&path, "[actions]\nrefresh_folder = [\"r\"]\n").unwrap();
    let folder = photo_folder(PHOTOS);
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        keymap: Some(path),
        ..Options::default()
    });
    app.wait_for_the_capture_facts();

    add_photo(&folder, "d.jpg", "2026:12:01 10:00:03");
    app.type_text("r");
    app.wait_for_the_refresh();

    assert_eq!(app.state().photos.photo_count(), 5);
}

#[test]
fn the_shortcut_sheet_lists_refresh_with_f5() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);

    app.press(Key::Function(1));

    assert!(app.shows_text("Refresh"));
    assert!(app.shows_text("F5"));
}

#[test]
fn refreshing_a_folder_nested_under_another_in_the_sidebar_works_the_same() {
    let root = tempfile::tempdir().unwrap();
    let nested = root.path().join("day1");
    std::fs::create_dir(&nested).unwrap();
    std::fs::write(
        nested.join("a.jpg"),
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
    )
    .unwrap();
    std::fs::write(
        root.path().join("top.jpg"),
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
    )
    .unwrap();
    let mut app = launch(Options {
        folder: Some(root.path().to_owned()),
        ..Options::default()
    });
    app.runtime.update(|state, transaction| {
        state.open_folder(&nested, transaction);
    });
    app.wait_for_the_capture_facts();

    std::fs::write(
        nested.join("b.jpg"),
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:01", 1),
    )
    .unwrap();
    app.refresh_with_f5();

    assert_eq!(app.visible_names(), ["a.jpg", "b.jpg"]);
}

#[test]
fn refreshing_the_sample_photos_changes_nothing() {
    let mut app = synthetic(12);
    app.click("c3");

    app.press(Key::Function(5));
    app.click("refresh-folder");

    assert_eq!(app.state().photos.photo_count(), 12);
    assert_eq!(app.state().browsing.cursor(), 3);
    assert!(!app.state().refresh.is_running());
    assert!(app.state().notices.toast().is_none());
}

#[test]
fn refreshing_a_folder_that_is_gone_says_so_and_dims_its_row() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    let path = folder.path().to_owned();
    let moved = path.with_extension("moved");
    rename_once_released(&path, &moved);

    app.press(Key::Function(5));
    app.wait_for_the_refresh();

    assert!(app.state().notices.toast().is_some());
    assert!(app.state().folder_list.rows()[0].is_out_of_reach());
    assert!(app.state().library_is_empty());
    std::fs::rename(&moved, &path).unwrap();
}

#[test]
fn the_icon_turns_once_for_every_refresh() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    let before = app.state().refresh.turns();

    app.refresh_with_f5();
    app.refresh_with_the_button();

    assert_eq!(app.state().refresh.turns(), before + 2);
}

#[test]
fn the_icon_turns_on_screen_for_f5_as_it_does_for_a_click() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.press(Key::Function(5));
    let turning_after_f5 = app.runtime.frame(1.0 / 60.0);
    app.wait_for_the_refresh();
    for _ in 0..120 {
        app.runtime.frame(1.0 / 60.0);
    }

    app.click("refresh-folder");
    let turning_after_a_click = app.runtime.frame(1.0 / 60.0);

    assert!(turning_after_a_click);
    assert!(turning_after_f5);
}

#[test]
fn the_window_goes_idle_once_the_icon_has_turned() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.refresh_with_f5();

    for _ in 0..120 {
        app.runtime.frame(1.0 / 60.0);
    }

    assert!(!app.runtime.frame(1.0 / 60.0));
}
