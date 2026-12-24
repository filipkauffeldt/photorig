use rune::DragOperation;
use tempfile::TempDir;

use super::*;

const PHOTO_WITH_SIDECAR: &str = "a.jpg";
const RAW_WITH_JPEG_AND_SIDECAR: &str = "b.NEF";
const PLAIN_PHOTO: &str = "c.jpg";
const ANOTHER_PLAIN_PHOTO: &str = "d.jpg";

fn folder_of_photos_with_their_files() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, bytes) in [
        (
            PHOTO_WITH_SIDECAR,
            jpeg_taken_with("Z 6", "2024:05:01 10:00:00", 1),
        ),
        ("a.xmp", b"<x/>".to_vec()),
        (RAW_WITH_JPEG_AND_SIDECAR, b"raw".to_vec()),
        ("b.jpg", jpeg_taken_with("Z 6", "2024:05:01 10:00:01", 1)),
        ("b.xmp", b"<x/>".to_vec()),
        (
            PLAIN_PHOTO,
            jpeg_taken_with("Z 6", "2024:05:01 10:00:02", 1),
        ),
        (
            ANOTHER_PLAIN_PHOTO,
            jpeg_taken_with("Z 6", "2024:05:01 10:00:03", 1),
        ),
    ] {
        std::fs::write(folder.path().join(name), bytes).unwrap();
    }
    folder
}

// b.NEF never gets a capture time, so the facts that arrive move it behind the other photos.
fn open_once_the_order_has_settled(folder: &TempDir) -> Harness {
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });
    app.wait_until("every photo listed in its final order", |state| {
        state.photos.image_count() == 4 && state.photos.has_read_every_capture_fact()
    });
    app
}

fn index_of(app: &Harness, file_name: &str) -> usize {
    app.state()
        .photos
        .records()
        .iter()
        .position(|record| {
            record
                .path
                .file_name()
                .is_some_and(|name| name == file_name)
        })
        .unwrap_or_else(|| panic!("no photo {file_name:?}"))
}

fn cell_of(app: &Harness, file_name: &str) -> String {
    format!("c{}", index_of(app, file_name))
}

fn canonical(folder: &TempDir, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| photorig_core::path::canonicalize(&folder.path().join(name)).unwrap())
        .collect()
}

fn drag_outs_started(app: &Harness) -> Vec<String> {
    app.runtime
        .events
        .iter()
        .filter(|event| event.starts_with("drag-out "))
        .cloned()
        .collect()
}

fn press_and_pull_away_from(app: &mut Harness, key: &str) {
    let (x, y) = app.position(key);
    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.settle();
    app.runtime.pointer_move(x + 15.0, y + 15.0);
    app.settle();
    app.runtime.pointer_move(x + 60.0, y + 40.0);
    app.settle();
    app.runtime.pointer_up(x + 60.0, y + 40.0);
    app.settle();
}

fn carried_paths(item: Option<rune::DragItem>) -> Vec<PathBuf> {
    item.expect("a drag item").paths().to_vec()
}

#[test]
fn dragging_a_selected_thumbnail_carries_every_selected_photo_with_its_companions_and_sidecars() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    app.click(&cell_of(&app, PHOTO_WITH_SIDECAR));
    app.click_holding(&cell_of(&app, RAW_WITH_JPEG_AND_SIDECAR), command());
    let grabbed = index_of(&app, RAW_WITH_JPEG_AND_SIDECAR);

    let carried = carried_paths(app.state().drag_out_from_thumbnail(grabbed));

    let mut wanted = canonical(&folder, &["a.jpg", "a.xmp", "b.NEF", "b.jpg", "b.xmp"]);
    let mut carried_sorted = carried.clone();
    wanted.sort();
    carried_sorted.sort();
    assert_eq!(carried_sorted, wanted);
}

#[test]
fn a_raw_photo_is_carried_before_its_companion_jpeg_and_sidecar() {
    let folder = folder_of_photos_with_their_files();
    let app = open_once_the_order_has_settled(&folder);

    let carried = carried_paths(
        app.state()
            .drag_out_of_photo(index_of(&app, RAW_WITH_JPEG_AND_SIDECAR)),
    );

    assert_eq!(carried, canonical(&folder, &["b.NEF", "b.jpg", "b.xmp"]));
}

#[test]
fn dragging_an_unselected_thumbnail_carries_only_that_photo() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    app.click(&cell_of(&app, PHOTO_WITH_SIDECAR));
    let grabbed = index_of(&app, PLAIN_PHOTO);

    let carried = carried_paths(app.state().drag_out_from_thumbnail(grabbed));

    assert_eq!(carried, canonical(&folder, &[PLAIN_PHOTO]));
}

#[test]
fn a_photo_without_companions_carries_just_its_file() {
    let folder = folder_of_photos_with_their_files();
    let app = open_once_the_order_has_settled(&folder);

    let carried = carried_paths(app.state().drag_out_of_photo(index_of(&app, PLAIN_PHOTO)));

    assert_eq!(carried, canonical(&folder, &[PLAIN_PHOTO]));
}

#[test]
fn the_drag_offers_only_a_copy() {
    let folder = folder_of_photos_with_their_files();
    let app = open_once_the_order_has_settled(&folder);

    let item = app
        .state()
        .drag_out_of_photo(index_of(&app, RAW_WITH_JPEG_AND_SIDECAR))
        .expect("a drag item");

    assert!(item.offers(DragOperation::Copy));
    assert!(!item.offers(DragOperation::Move));
    assert!(!item.offers(DragOperation::Link));
    assert!(!item.drops_within_app());
}

#[test]
fn a_photo_whose_files_are_gone_offers_no_drag() {
    let folder = folder_of_photos_with_their_files();
    let app = open_once_the_order_has_settled(&folder);
    let vanished = index_of(&app, PLAIN_PHOTO);
    std::fs::remove_file(folder.path().join(PLAIN_PHOTO)).unwrap();

    assert!(app.state().drag_out_of_photo(vanished).is_none());
}

#[test]
fn pulling_a_thumbnail_away_starts_a_drag_and_leaves_the_selection_alone() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    app.click(&cell_of(&app, PHOTO_WITH_SIDECAR));
    let selected_before = app.selected();
    let cursor_before = app.state().browsing.cursor();
    let cell = cell_of(&app, PLAIN_PHOTO);

    press_and_pull_away_from(&mut app, &cell);

    let started = drag_outs_started(&app);
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(started[0].contains(&cell), "{started:?}");
    assert_eq!(app.selected(), selected_before);
    assert_eq!(app.state().browsing.cursor(), cursor_before);
}

#[test]
fn a_short_press_on_a_thumbnail_still_selects_it() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    let cell = cell_of(&app, PLAIN_PHOTO);

    app.click(&cell);

    assert_eq!(app.selected(), [index_of(&app, PLAIN_PHOTO)]);
    assert!(drag_outs_started(&app).is_empty());
}

#[test]
fn shift_click_and_command_click_still_extend_the_selection() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    let visible = app.state().browsing.order().visible().to_vec();
    let first = format!("c{}", visible[0]);
    let last = format!("c{}", visible[visible.len() - 1]);

    app.click(&first);
    app.click_holding(&last, shift());

    assert_eq!(app.selected().len(), 4);
    assert!(drag_outs_started(&app).is_empty());
}

#[test]
fn pulling_a_filmstrip_frame_away_starts_a_drag() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    app.type_text("e");
    let frame = format!("s{}", app.state().browsing.cursor());

    press_and_pull_away_from(&mut app, &frame);

    let started = drag_outs_started(&app);
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(started[0].contains(&frame), "{started:?}");
}

#[test]
fn a_filmstrip_frame_in_the_selection_carries_the_whole_selection() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    app.click(&cell_of(&app, PLAIN_PHOTO));
    app.click_holding(&cell_of(&app, ANOTHER_PLAIN_PHOTO), command());

    let carried = carried_paths(
        app.state()
            .drag_out_from_thumbnail(index_of(&app, PLAIN_PHOTO)),
    );

    assert_eq!(carried.len(), 2);
}

#[test]
fn pulling_a_compare_pane_away_starts_a_drag_of_that_pane_alone() {
    let folder = folder_of_photos_with_their_files();
    let mut app = open_once_the_order_has_settled(&folder);
    app.click(&cell_of(&app, PHOTO_WITH_SIDECAR));
    app.click_holding(&cell_of(&app, PLAIN_PHOTO), command());
    app.type_text("v");
    let pane = format!("pane{}", index_of(&app, PLAIN_PHOTO));

    press_and_pull_away_from(&mut app, &pane);

    let started = drag_outs_started(&app);
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(started[0].contains(&pane), "{started:?}");
}
