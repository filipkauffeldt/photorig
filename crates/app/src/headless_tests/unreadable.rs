use std::sync::Arc;

use photorig_core::Action;
use rune::{Key, Tx};

use super::zoom::grey_jpeg;
use super::*;
use crate::library::Item;
use crate::loader::Loader;
use crate::shooting_info::tests::raw_with_recorded_size_and_previews;

fn wait_for_unreadable(app: &mut Harness, indices: &[usize]) {
    app.wait_until("the unreadable photos", |state| {
        indices
            .iter()
            .all(|&index| state.loader.is_unreadable(index))
    });
    app.settle();
}

fn text_of(app: &Harness, key: &str) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
}

fn assert_placeholder(app: &Harness, key: &str, labeled: bool) {
    assert!(app.shows(key) && app.shows(&format!("{key}-icon")));
    assert_eq!(
        text_of(app, &format!("{key}-label")).as_deref(),
        labeled.then_some("Unreadable")
    );
}

#[test]
fn an_unreadable_photo_shows_a_photo_shaped_placeholder_in_every_view() {
    let folder = photo_folder(&[("good.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    std::fs::write(folder.path().join("broken.jpg"), b"not a photo").unwrap();
    std::fs::write(folder.path().join("empty.NEF"), b"").unwrap();
    let mut app = open_listed_folder(&folder, 3);
    let good = index_of_named_photo(&app, "good.jpg");
    let broken = index_of_named_photo(&app, "broken.jpg");
    let empty = index_of_named_photo(&app, "empty.NEF");
    wait_for_unreadable(&mut app, &[broken, empty]);

    for index in [broken, empty] {
        let key = format!("unreadable{index}");
        assert_placeholder(&app, &key, true);
        let [_, _, width, height] = rect_of(&app, &key);
        assert!(width > 60.0 && height > 40.0, "{width} x {height}");
        assert!((width / height - 1.5).abs() < 0.05, "{width} x {height}");
    }

    app.click(&format!("c{good}"));
    app.type_text("e");
    app.wait_for_the_shown_picture();
    let strip_key = format!("strip-unreadable{broken}");
    assert_placeholder(&app, &strip_key, false);
    assert!(!app.shows_text("Unreadable"));

    app.click(&format!("s{broken}"));
    app.settle();
    assert_placeholder(&app, "stage-unreadable", true);

    app.type_text("g");
    app.click(&format!("c{good}"));
    app.click_holding(&format!("c{broken}"), command());
    app.type_text("v");
    app.settle();
    let pane_key = format!("pane-unreadable{broken}");
    assert_placeholder(&app, &pane_key, true);
    assert!(!app.shows(&format!("pane-unreadable{good}")));
}

#[cfg(unix)]
#[test]
fn a_damaged_small_preview_still_shows_the_good_large_one_in_single_view() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.NEF");
    let small = grey_jpeg(400, 300);
    let large = grey_jpeg(800, 600);
    let scan_start = small
        .windows(2)
        .position(|pair| pair == [0xff, 0xda])
        .unwrap();
    std::fs::write(
        &path,
        raw_with_recorded_size_and_previews(1, (800, 600), &[&small[..scan_start + 4], &large]),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let mut app = open_listed_folder(&folder, 1);
    wait_for_unreadable(&mut app, &[0]);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(app.state().loader.is_unreadable(0));
    app.type_text("e");
    app.wait_for_the_shown_picture();
    app.settle();

    assert!(app.state().loader.is_unreadable(0));
    assert!(app.shows("picture"));
    assert!(!app.shows("stage-unreadable"));
    assert!(!app.shows_text("Unreadable"));
}

#[test]
fn a_failed_full_size_read_keeps_a_working_thumbnail_in_the_grid() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.NEF");
    let small = grey_jpeg(400, 300);
    let large = grey_jpeg(800, 600);
    let scan_start = large
        .windows(2)
        .position(|pair| pair == [0xff, 0xda])
        .unwrap();
    let raw =
        raw_with_recorded_size_and_previews(1, (800, 600), &[&small, &large[..scan_start + 4]]);
    std::fs::write(&path, raw).unwrap();
    let item = Item::File {
        path,
        companion: None,
        voice_memo: None,
    };
    assert!(item.full().is_err());
    let mut app = open_listed_folder(&folder, 1);
    app.wait_until("the thumbnail", |state| {
        state.thumbnails.decoded(0).is_some()
    });
    app.runtime.update(|state, transaction| {
        let items: Arc<[Item]> = (state.photos.records().iter())
            .map(|record| Item::File {
                path: record.path.clone(),
                companion: record.companion.clone(),
                voice_memo: record.voice_memo.clone(),
            })
            .collect();
        state.loader = Arc::new(Loader::new(items, true));
        state.open_single_view();
        state.apply(Action::ZoomToggle, &mut Tx::default());
        while state.apply_loader_events(transaction) {}
        state.return_to_grid(transaction);
    });
    app.settle();

    assert!(!app.shows("unreadable0"));
    assert!(app.state().thumbnails.decoded(0).is_some());
}

#[cfg(unix)]
#[test]
fn refreshing_retries_an_unreadable_photo_when_the_file_is_unchanged() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, SystemTime};

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.jpg");
    std::fs::write(
        &path,
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
    )
    .unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(30))
        .unwrap();
    drop(file);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let mut app = open_listed_folder(&folder, 1);
    wait_for_unreadable(&mut app, &[0]);

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| !state.refresh.is_refreshing_folder());

    assert!(!app.state().loader.is_unreadable(0));
    app.wait_until("the retried thumbnail", |state| {
        state.thumbnails.decoded(0).is_some()
    });
    app.settle();
    assert!(!app.shows("unreadable0"));
}

#[test]
fn an_unreadable_photo_can_still_be_tagged_renamed_and_deleted() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.jpg"), b"not a photo").unwrap();
    let mut app = open_listed_folder(&folder, 1);
    wait_for_unreadable(&mut app, &[0]);

    app.click("c0");
    app.type_text("t");
    assert_eq!(app.selected(), [0]);
    assert!(app.state().photos.records()[0].tagged);

    app.runtime.update(|state, transaction| {
        state.apply(Action::RenameSelection, transaction);
        state.rename_template_mut().unwrap().text = "renamed".into();
    });
    app.press(Key::Enter);
    app.wait_for_the_file_operation();
    assert_eq!(app.visible_names(), ["renamed.jpg"]);

    app.runtime.update(|state, transaction| {
        state.apply(Action::DeleteSelection, transaction);
    });
    app.press(Key::Enter);
    let request = app.runtime.take_trash_requests().remove(0);
    for path in &request.paths {
        std::fs::remove_file(path).unwrap();
    }
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();
    assert_eq!(app.state().photos.photo_count(), 0);
}
