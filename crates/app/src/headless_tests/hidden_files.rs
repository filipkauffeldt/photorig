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
    for name in [
        "a.HEIC",
        "b.HEIC",
        "c.tif",
        "clip1.MOV",
        "clip2.mov",
        "clip3.MOV",
        "notes.txt",
    ] {
        write_file(&with_hidden, name);
    }
    let without_hidden = photo_folder(&[("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01")]);
    let mut app = open(&with_hidden);

    assert!(app.shows_text("5 not shown"));
    assert_eq!(
        tooltip_over(&mut app, "files-not-shown").as_deref(),
        Some("3 MOV, 1 HEIC, 1 TIF")
    );
    assert_eq!(
        accessible_label(&app, "files-not-shown").as_deref(),
        Some("5 files not shown: 3 MOV, 1 HEIC, 1 TIF")
    );

    app.runtime.update(|state, transaction| {
        state.open_folder(without_hidden.path(), transaction);
    });
    app.settle();

    assert!(!app.shows("files-not-shown"));
    assert!(!app.shows_text("5 not shown"));

    write_file(&without_hidden, "clip.MP4");
    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| !state.is_refreshing_folder());
    app.wait_for_the_capture_facts();

    assert!(app.shows_text("1 not shown"));
    assert_eq!(
        tooltip_over(&mut app, "files-not-shown").as_deref(),
        Some("1 MP4")
    );
}

#[test]
fn an_empty_grid_lists_the_files_not_shown_unless_a_filter_hides_photos() {
    let empty = tempfile::tempdir().unwrap();
    let mut app = open(&empty);
    assert!(app.shows_text("No images"));
    assert!(!app.shows("empty-files-not-shown"));
    assert!(!app.shows("files-not-shown"));

    let videos = tempfile::tempdir().unwrap();
    write_file(&videos, "clip.MOV");
    write_file(&videos, "second.mp4");
    app.runtime.update(|state, transaction| {
        state.open_folder(videos.path(), transaction);
    });
    app.settle();

    assert!(app.shows_text("No images"));
    assert!(app.shows_text("2 files not shown"));
    assert!(app.shows_text("1 MOV, 1 MP4"));
    assert!(app.shows_text("2 not shown"));
    assert_eq!(tooltip_over(&mut app, "empty-files-not-shown"), None);
    assert_eq!(accessible_label(&app, "empty-files-not-shown"), None);
    assert_eq!(accessible_label(&app, "empty-files-not-shown-types"), None);

    let single = tempfile::tempdir().unwrap();
    write_file(&single, "solo.MP4");
    app.runtime.update(|state, transaction| {
        state.open_folder(single.path(), transaction);
    });
    app.settle();
    assert!(app.shows_text("1 file not shown"));
    assert!(app.shows_text("1 MP4"));

    let filtered = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    write_file(&filtered, "clip.MOV");
    app.runtime.update(|state, transaction| {
        state.open_folder(filtered.path(), transaction);
    });
    app.settle();
    app.click("filter-untagged");

    assert!(app.shows_text("No images"));
    assert!(!app.shows("empty-files-not-shown"));
    assert!(!app.shows("empty-files-not-shown-types"));
    assert!(app.shows_text("1 not shown"));
}

#[test]
fn an_empty_grid_wraps_many_types_inside_a_narrow_grid() {
    let folder = tempfile::tempdir().unwrap();
    for name in [
        "a.HEIC", "b.HEIF", "c.HIF", "d.AVIF", "e.TIF", "f.TIFF", "g.PNG", "h.PSD", "i.WEBP",
        "j.GIF", "k.BMP", "l.3FR", "m.FFF", "n.IIQ", "o.X3F", "p.CRW", "q.GPR", "r.RWL", "s.MOV",
        "t.MP4", "u.M4V", "v.AVI", "w.MTS", "x.M2TS", "y.MXF", "z.CRM", "aa.NEV", "ab.R3D",
        "ac.BRAW",
    ] {
        write_file(&folder, name);
    }
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let app = launch_in_a_window(options, tempfile::tempdir().unwrap(), SHORT_WINDOW);

    assert!(app.shows_text("No images"));
    assert!(app.shows_text("29 files not shown"));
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
