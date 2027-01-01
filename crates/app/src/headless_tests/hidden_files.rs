use rune::Key;

use super::*;

fn tooltip_over(app: &mut Harness, key: &str) -> Option<String> {
    let (x, y) = app.position(key);
    app.runtime.pointer_move(0.0, 0.0);
    app.settle();
    app.runtime.pointer_move(x, y);
    for _ in 0..180 {
        app.runtime.frame(1.0 / 60.0);
    }
    app.runtime.help_tooltip().map(|(text, _)| text.to_owned())
}

fn accessible_label(app: &Harness, key: &str) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.label)
}

fn write_file(folder: &TempDir, name: &str) {
    std::fs::write(folder.path().join(name), b"").unwrap();
}

#[test]
fn the_footer_counts_files_not_shown_across_folder_switches_and_refreshes() {
    let with_hidden = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    for name in ["a.AVIF", "c.gif", "d.BMP", "e.bmp", "f.BMP", "notes.txt"] {
        write_file(&with_hidden, name);
    }
    let without_hidden = photo_folder(&[("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01")]);
    let mut app = open(&with_hidden);

    assert!(app.shows_text("5 not shown"));
    assert_eq!(
        tooltip_over(&mut app, "files-not-shown").as_deref(),
        Some("3 BMP, 1 AVIF, 1 GIF")
    );
    assert_eq!(
        accessible_label(&app, "files-not-shown").as_deref(),
        Some("5 files not shown: 3 BMP, 1 AVIF, 1 GIF")
    );

    app.runtime.update(|state, transaction| {
        state.open_folder(without_hidden.path(), transaction);
    });
    app.settle();

    assert!(!app.shows("files-not-shown"));
    assert!(!app.shows_text("5 not shown"));

    write_file(&without_hidden, "clip.WEBP");
    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| !state.refresh.is_running());
    app.wait_for_the_capture_facts();

    assert!(app.shows_text("1 not shown"));
    assert_eq!(
        tooltip_over(&mut app, "files-not-shown").as_deref(),
        Some("1 WEBP")
    );
}

#[test]
fn an_empty_grid_lists_the_files_not_shown_unless_a_filter_hides_photos() {
    let empty = tempfile::tempdir().unwrap();
    let mut app = open(&empty);
    assert!(app.shows_text("No images"));
    assert!(!app.shows("empty-files-not-shown"));
    assert!(!app.shows("files-not-shown"));

    let unreadable_types = tempfile::tempdir().unwrap();
    write_file(&unreadable_types, "scan.BMP");
    write_file(&unreadable_types, "second.webp");
    app.runtime.update(|state, transaction| {
        state.open_folder(unreadable_types.path(), transaction);
    });
    app.settle();

    assert!(app.shows_text("No images"));
    assert!(app.shows_text("2 files not shown"));
    assert!(app.shows_text("1 BMP, 1 WEBP"));
    assert!(app.shows_text("2 not shown"));
    assert_eq!(tooltip_over(&mut app, "empty-files-not-shown"), None);
    assert_eq!(accessible_label(&app, "empty-files-not-shown"), None);
    assert_eq!(accessible_label(&app, "empty-files-not-shown-types"), None);

    let single = tempfile::tempdir().unwrap();
    write_file(&single, "solo.WEBP");
    app.runtime.update(|state, transaction| {
        state.open_folder(single.path(), transaction);
    });
    app.settle();
    assert!(app.shows_text("1 file not shown"));
    assert!(app.shows_text("1 WEBP"));

    let filtered = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    write_file(&filtered, "clip.BMP");
    app.runtime.update(|state, transaction| {
        state.open_folder(filtered.path(), transaction);
    });
    app.wait_until("the only photo", |state| {
        state.photos.image_count() == 1 && state.photos.has_read_every_photo()
    });
    app.click("filter-tagged");

    assert!(app.shows_text("No images"));
    assert!(!app.shows("empty-files-not-shown"));
    assert!(!app.shows("empty-files-not-shown-types"));
    assert!(app.shows_text("1 not shown"));
}

#[test]
fn an_empty_grid_wraps_many_types_inside_a_narrow_grid() {
    let folder = tempfile::tempdir().unwrap();
    for file_type in [
        "AVIF", "WEBP", "GIF", "BMP", "3FR", "FFF", "IIQ", "X3F", "CRW", "GPR", "RWL",
    ] {
        // Three-digit counts make the list longer than one line.
        for number in 0..100 {
            write_file(&folder, &format!("{number}.{file_type}"));
        }
    }
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let narrow_window = (820.0, 614.0);
    let app = launch_in_a_window(options, tempfile::tempdir().unwrap(), narrow_window);

    assert!(app.shows_text("No images"));
    assert!(app.shows_text("1,100 files not shown"));
    let grid = rect_of(&app, "empty-grid");
    let count = rect_of(&app, "empty-files-not-shown");
    let types = rect_of(&app, "empty-files-not-shown-types");
    assert_inside_window("empty-grid", grid);
    assert!(
        types[0] >= grid[0] - 0.5 && types[0] + types[2] <= grid[0] + grid[2] + 0.5,
        "types at {types:?} leave the grid at {grid:?}"
    );
    assert!(
        types[1] >= grid[1] - 0.5 && types[1] + types[3] <= grid[1] + grid[3] + 0.5,
        "types at {types:?} leave the grid at {grid:?}"
    );
    assert!(
        types[3] > count[3] * 1.5,
        "types wrapped to {} points beside the count's {}",
        types[3],
        count[3]
    );
}
