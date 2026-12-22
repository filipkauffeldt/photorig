use photorig_core::Action;
use rune::{Key, Tx};

use super::*;

const SECONDS: u32 = 75;

// ISO/IEC 14496-12: a movie that is only its header, `mvhd`, stating the length.
pub(super) fn movie_of(seconds: u32) -> Vec<u8> {
    let boxed = |kind: &[u8; 4], body: &[u8]| {
        let length = u32::try_from(body.len() + 8).unwrap();
        [&length.to_be_bytes()[..], kind, body].concat()
    };
    let header = [0, 0, 0, 1, seconds].map(u32::to_be_bytes).concat();
    boxed(b"moov", &boxed(b"mvhd", &header))
}

fn folder_with_a_photo_and_a_video() -> TempDir {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    std::fs::write(folder.path().join("clip.MOV"), movie_of(SECONDS)).unwrap();
    folder
}

pub(super) fn label_of(app: &Harness, key: &str) -> Option<String> {
    let label = format!("{key}-label");
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(label.as_str()))
        .and_then(|element| element.text)
}

fn index_of(app: &Harness, name: &str) -> usize {
    (0..app.state().photos.image_count())
        .find(|&index| app.state().photos.image_name(index) == name)
        .unwrap_or_else(|| panic!("no file {name}"))
}

#[test]
fn a_video_stands_as_a_tile_with_its_type_and_length_in_every_view() {
    let folder = folder_with_a_photo_and_a_video();
    let mut app = open_listed_folder(&folder, 2);
    let (photo, video) = (index_of(&app, "a.jpg"), index_of(&app, "clip.MOV"));
    app.wait_until("the length of the video", |state| {
        state.loader.video_length(video).is_some()
    });
    app.settle();

    let grid = format!("unreadable{video}");
    assert_eq!(label_of(&app, &grid).as_deref(), Some("MOV · 1:15"));

    app.click(&format!("c{video}"));
    app.type_text("e");
    app.settle();
    assert_eq!(
        label_of(&app, "stage-unreadable").as_deref(),
        Some("MOV · 1:15")
    );
    app.runtime.update(|state, _| {
        state.apply(Action::ZoomIn, &mut Tx::default());
    });
    app.settle();
    assert!(app.shows("stage-unreadable"));

    app.type_text("g");
    app.click(&format!("c{photo}"));
    app.click_holding(&format!("c{video}"), command());
    app.type_text("v");
    app.settle();
    assert_eq!(
        label_of(&app, &format!("pane-unreadable{video}")).as_deref(),
        Some("MOV · 1:15")
    );
    assert!(!app.state().loader.is_unreadable(video));
    assert!(!app.shows_text("Unreadable"));
}

#[test]
fn rotating_a_selection_leaves_its_videos_as_they_are() {
    let folder = folder_with_a_photo_and_a_video();
    let mut app = open_listed_folder(&folder, 2);
    let (photo, video) = (index_of(&app, "a.jpg"), index_of(&app, "clip.MOV"));
    app.command_key('a');

    app.runtime.update(|state, _| {
        state.apply(Action::RotateRight, &mut Tx::default());
    });
    app.settle();

    assert!(app.state().photos.turns_of(photo).swaps_sides());
    assert!(!app.state().photos.turns_of(video).swaps_sides());
}

#[test]
fn the_upload_dialog_says_videos_go_unchanged_when_photos_are_saved_as_jpeg() {
    let folder = folder_with_a_photo_and_a_video();
    let mut app = open_listed_folder(&folder, 2);
    app.command_key('a');
    app.runtime.update(|state, transaction| {
        state.apply(Action::OpenUploadDialog, transaction);
    });
    app.settle();
    assert!(app.shows("upload-dialog"));
    assert!(!app.shows("upload-videos"));

    app.click_view("JPEG");

    assert!(app.shows("upload-videos"));
}

fn text_of(app: &Harness, key: &str) -> String {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
        .unwrap_or_else(|| panic!("no text at {key}"))
}

fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

#[test]
fn what_is_counted_is_called_files_while_a_video_is_among_it() {
    let folder = folder_with_a_photo_and_a_video();
    let mut app = open_listed_folder(&folder, 2);
    let video = index_of(&app, "clip.MOV");
    app.settle();
    assert!(text_of(&app, "counts").starts_with("2 files · "));

    app.click(&format!("c{video}"));
    app.runtime.update(|state, transaction| {
        state.apply(Action::DeleteSelection, transaction);
    });
    app.settle();
    assert!(app.shows_text("1 file"));
    app.press(Key::Enter);
    let request = app.runtime.take_trash_requests().remove(0);
    for path in &request.paths {
        std::fs::remove_file(path).unwrap();
    }
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();

    assert_eq!(toast_message(&app).as_deref(), Some("Deleted 1 file"));
    assert!(text_of(&app, "counts").starts_with("1 photo"));
}

#[test]
fn a_resized_export_says_its_videos_are_copied_unchanged() {
    let folder = folder_with_a_photo_and_a_video();
    let mut app = open_listed_folder(&folder, 2);
    let target = tempfile::tempdir().unwrap();
    app.command_key('a');
    app.key_with(Key::Command('e'), shift_command());
    app.settle();
    assert!(!app.shows("export-videos"));

    app.click("export-resize-toggle");
    assert!(app.shows("export-videos"));
    app.click("export-browse");
    app.runtime
        .resolve_file_dialog(Some(target.path().to_owned()))
        .unwrap();
    app.settle();
    app.click("export-run");

    app.wait_until("the export finishes", |state| {
        state
            .notices
            .toast()
            .is_some_and(|toast| toast.message == "Exported 2 files")
    });
}
