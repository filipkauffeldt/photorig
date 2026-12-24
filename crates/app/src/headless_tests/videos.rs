use photorig_core::Action;
use rune::{Key, Tx};

use super::*;
use crate::clip_picture::tests::{grey_jpeg, movie_with_picture};
use crate::facts::tests::jpeg_taken_with;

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

fn folder_with_a_photo_and_a_clip_holding(picture: &[u8]) -> TempDir {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let clip = movie_with_picture(SECONDS, picture);
    std::fs::write(folder.path().join("clip.MOV"), clip).unwrap();
    folder
}

fn text_of_length(app: &Harness, key: &str) -> Option<String> {
    let length = format!("{key}-length");
    app.shows(&length).then(|| text_of(app, &length))
}

#[test]
fn a_video_shows_the_picture_stored_with_it_and_its_length_in_every_view() {
    let folder = folder_with_a_photo_and_a_clip_holding(&grey_jpeg(640, 360));
    let mut app = open_listed_folder(&folder, 2);
    let (photo, video) = (index_of(&app, "a.jpg"), index_of(&app, "clip.MOV"));
    app.wait_until("the picture of the video", |state| {
        state.loader.video_picture_size(video).is_some()
    });
    app.settle();

    let grid = format!("video{video}");
    assert_eq!(text_of_length(&app, &grid).as_deref(), Some("1:15"));
    assert!(!app.shows(&format!("unreadable{video}")));

    app.click(&format!("c{video}"));
    app.type_text("e");
    app.wait_until("the large picture", |state| {
        (state.loupe.images.get(&video))
            .is_some_and(|image| image.textures.screen.size() == (640, 360))
    });
    app.settle();
    assert_eq!(
        text_of_length(&app, &format!("large-video{video}")).as_deref(),
        Some("1:15")
    );
    assert!(app.shows(&format!("strip-video{video}")));

    app.type_text("g");
    app.click(&format!("c{photo}"));
    app.click_holding(&format!("c{video}"), command());
    app.type_text("v");
    app.settle();
    assert!(app.shows(&format!("large-video{video}")));
    assert!(!app.shows_text("Unreadable"));
}

#[test]
fn a_small_picture_of_a_video_is_not_drawn_above_its_own_size() {
    let folder = folder_with_a_photo_and_a_clip_holding(&grey_jpeg(160, 90));
    let mut app = open_listed_folder(&folder, 2);
    let video = index_of(&app, "clip.MOV");
    app.wait_until("the picture of the video", |state| {
        state.loader.video_picture_size(video).is_some()
    });

    app.click(&format!("c{video}"));
    app.type_text("e");
    app.wait_until("the large picture", |state| {
        (state.loupe.images.get(&video)).is_some_and(|image| image.textures.screen.size().0 > 0)
    });
    app.settle();

    let [.., width, height] = rect_of(&app, "picture");
    let scale = app.state().window.display_scale();
    assert_eq!((width * scale, height * scale), (160.0, 90.0));
}

#[test]
fn zooming_in_on_a_video_asks_for_no_full_picture_and_keeps_its_large_one() {
    let folder = folder_with_a_photo_and_a_clip_holding(&grey_jpeg(1920, 1080));
    let mut app = open_listed_folder(&folder, 2);
    let video = index_of(&app, "clip.MOV");
    app.click(&format!("c{video}"));
    app.type_text("e");
    app.wait_for_the_shown_picture();

    for action in [Action::ZoomActualSize, Action::ZoomIn] {
        app.runtime.update(move |state, _| {
            state.apply(action, &mut Tx::default());
        });
        app.settle();
    }

    assert!(app.state().browsing.zoomed_level().is_some());
    let image = &app.state().loupe.images[&video];
    assert!(app.state().current_photo_holds_what_it_asked_for());
    assert_eq!(image.textures.screen.size(), (1920, 1080));
}

#[test]
fn a_video_whose_picture_cannot_be_decoded_keeps_its_tile() {
    // Cut off before its picture data, so that its size still reads.
    let picture = grey_jpeg(640, 360);
    let start_of_scan = (picture.windows(2))
        .position(|marker| marker == [0xff, 0xda])
        .unwrap();
    let folder = folder_with_a_photo_and_a_clip_holding(&picture[..start_of_scan]);
    let mut app = open_listed_folder(&folder, 2);
    let video = index_of(&app, "clip.MOV");
    app.wait_until("the length of the video", |state| {
        state.loader.video_length(video).is_some()
    });
    app.settle();

    let grid = format!("unreadable{video}");
    assert_eq!(label_of(&app, &grid).as_deref(), Some("MOV · 1:15"));
    assert!(!app.state().loader.is_unreadable(video));
    assert!(app.state().loader.video_picture_size(video).is_none());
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

#[test]
fn a_clip_without_a_stored_picture_shows_the_thm_beside_it_turned_by_its_own_exif() {
    const TURNED_A_QUARTER: u16 = 6;
    let folder = folder_with_a_photo_and_a_clip_holding(&grey_jpeg(640, 360));
    let upright = jpeg_taken_with("", "2026:12:01 10:00:00", TURNED_A_QUARTER);
    // An MXF clip is no ISO movie, so nothing of the clip itself can be read.
    std::fs::write(folder.path().join("bare.MXF"), b"not a movie").unwrap();
    std::fs::write(folder.path().join("bare.THM"), &upright).unwrap();
    std::fs::write(folder.path().join("clip.THM"), &upright).unwrap();
    // Only a file that cannot be opened gives no movie information at all.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let unreadable = std::fs::Permissions::from_mode(0o000);
        std::fs::set_permissions(folder.path().join("bare.MXF"), unreadable).unwrap();
    }
    let mut app = open_listed_folder(&folder, 3);
    let (bare, embedded) = (index_of(&app, "bare.MXF"), index_of(&app, "clip.MOV"));
    app.wait_until("the pictures of the videos", |state| {
        state.loader.video_picture_size(bare).is_some()
            && state.loader.video_picture_size(embedded).is_some()
    });
    app.settle();

    assert_eq!(app.state().loader.video_picture_size(bare), Some((32, 48)));
    assert_eq!(
        app.state().loader.video_picture_size(embedded),
        Some((640, 360))
    );
    assert!(app.shows(&format!("video{bare}")));

    app.click(&format!("c{bare}"));
    app.type_text("e");
    app.wait_until("the large picture", |state| {
        (state.loupe.images.get(&bare))
            .is_some_and(|image| image.textures.screen.size() == (32, 48))
    });
}
