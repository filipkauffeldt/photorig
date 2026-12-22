use super::*;
use crate::state::UploadMark;

fn mark_photo(app: &mut Harness, index: usize, mark: UploadMark) {
    app.runtime.update(|state, _| {
        let photo = state.photos.records()[index].path.clone();
        state.uploads.set_mark(photo, mark);
    });
    app.settle();
}

fn clear_mark(app: &mut Harness, index: usize) {
    app.runtime.update(|state, _| {
        let photo = state.photos.records()[index].path.clone();
        state.uploads.clear_sending_mark(&photo);
    });
    app.settle();
}

fn grid_spinner(index: usize) -> String {
    format!("upload-spinner{index}")
}

fn grid_arrow(index: usize) -> String {
    format!("upload-arrow{index}")
}

fn grid_failed(index: usize) -> String {
    format!("upload-failed{index}")
}

fn strip_spinner(index: usize) -> String {
    format!("strip-upload-spinner{index}")
}

fn strip_arrow(index: usize) -> String {
    format!("strip-upload-arrow{index}")
}

fn strip_failed(index: usize) -> String {
    format!("strip-upload-failed{index}")
}

fn painted_icon(app: &mut Harness, key: &str) -> (String, Option<rune::Color>, f32) {
    let snapshot = app.runtime.frame_snapshot(1.0 / 60.0).snapshot;
    let elements = app.runtime.elements();
    let index = elements
        .iter()
        .position(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"));
    let opacity = elements[index].opacity;
    let (name, tint) = snapshot
        .commands
        .into_iter()
        .find_map(|command| match command {
            rune::PaintCommand::Icon {
                element_index: Some(icon_index),
                name,
                tint,
                ..
            } if icon_index == index => Some((name.into_owned(), tint)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no icon painted for {key:?}"));
    (name, tint, opacity)
}

fn marked_grid() -> Harness {
    let mut app = synthetic(40);
    mark_photo(&mut app, 4, UploadMark::Sending);
    mark_photo(&mut app, 5, UploadMark::Sent);
    mark_photo(&mut app, 6, UploadMark::Failed);
    app
}

fn is_drawing_continuously(app: &mut Harness) -> bool {
    app.runtime.frame(1.0 / 60.0) || app.runtime.wake_deadline().is_some()
}

#[test]
fn a_photo_that_is_uploading_shows_a_spinner_instead_of_the_arrow() {
    let app = marked_grid();

    assert!(app.shows(&grid_spinner(4)));
    assert!(!app.shows(&grid_arrow(4)));
}

#[test]
fn a_sent_photo_keeps_the_arrow() {
    let app = marked_grid();

    assert!(app.shows(&grid_arrow(5)));
    assert!(!app.shows(&grid_spinner(5)));
}

#[test]
fn a_failed_mark_and_a_sent_mark_draw_different_icons() {
    let mut app = marked_grid();
    assert!(app.shows(&grid_failed(6)));
    assert!(!app.shows(&grid_arrow(6)));
    assert!(!app.shows(&grid_spinner(6)));

    let sent = painted_icon(&mut app, &grid_arrow(5));
    let failed = painted_icon(&mut app, &grid_failed(6));

    assert_eq!(sent.0, "arrow-up");
    assert_ne!(failed.0, sent.0);
    assert_eq!(failed.1, sent.1);
    assert_eq!(failed.2, sent.2);
}

#[test]
fn a_photo_without_an_upload_shows_neither() {
    let app = marked_grid();

    assert!(!app.shows(&grid_arrow(7)));
    assert!(!app.shows(&grid_failed(7)));
    assert!(!app.shows(&grid_spinner(7)));
}

#[test]
fn the_spinner_gives_way_to_the_arrow_when_the_upload_is_sent() {
    let mut app = synthetic(40);
    mark_photo(&mut app, 4, UploadMark::Sending);
    mark_photo(&mut app, 4, UploadMark::Sent);

    assert!(app.shows(&grid_arrow(4)));
    assert!(!app.shows(&grid_spinner(4)));
}

#[test]
fn the_filmstrip_shows_the_spinner_for_the_photo_that_is_uploading() {
    let mut app = synthetic(40);
    mark_photo(&mut app, 1, UploadMark::Sending);
    mark_photo(&mut app, 2, UploadMark::Sent);
    mark_photo(&mut app, 3, UploadMark::Failed);
    app.type_text("e");

    assert!(app.shows(&strip_spinner(1)));
    assert!(!app.shows(&strip_arrow(1)));
    assert!(app.shows(&strip_arrow(2)));
    assert!(app.shows(&strip_failed(3)));
    assert!(!app.shows(&strip_arrow(3)));
}

#[test]
fn the_spinner_takes_the_place_and_size_of_the_mark_in_the_grid() {
    let mut app = synthetic(40);
    mark_photo(&mut app, 4, UploadMark::Failed);
    let mark = rect_of(&app, &grid_failed(4));
    let marks_row = rect_of(&app, "marks4");
    mark_photo(&mut app, 4, UploadMark::Sending);

    assert_eq!(rect_of(&app, &grid_spinner(4)), mark);
    assert_eq!(rect_of(&app, "marks4"), marks_row);
}

#[test]
fn the_spinner_takes_the_place_and_size_of_the_mark_in_the_filmstrip() {
    let mut app = synthetic(40);
    mark_photo(&mut app, 0, UploadMark::Failed);
    app.type_text("e");
    app.wait_for_the_strip_pictures();
    let mark = rect_of(&app, &strip_failed(0));
    let tag = rect_of(&app, "tag0");
    mark_photo(&mut app, 0, UploadMark::Sending);

    assert_eq!(rect_of(&app, &strip_spinner(0)), mark);
    assert_eq!(rect_of(&app, "tag0"), tag);
}

#[test]
fn the_app_keeps_drawing_while_a_visible_photo_is_uploading() {
    let mut app = marked_grid();

    assert!(is_drawing_continuously(&mut app));
}

#[test]
fn the_app_goes_idle_when_only_sent_and_failed_photos_are_marked() {
    let mut app = synthetic(40);
    mark_photo(&mut app, 5, UploadMark::Sent);
    mark_photo(&mut app, 6, UploadMark::Failed);

    assert!(!is_drawing_continuously(&mut app));
    assert_eq!(app.runtime.wake_deadline(), None);
}

#[test]
fn the_app_goes_idle_again_when_the_last_upload_ends() {
    let mut app = marked_grid();
    clear_mark(&mut app, 4);

    assert!(!is_drawing_continuously(&mut app));
    assert_eq!(app.runtime.wake_deadline(), None);
}

#[test]
fn the_app_goes_idle_when_the_uploading_photo_is_scrolled_out_of_sight() {
    let mut app = synthetic(400);
    mark_photo(&mut app, 4, UploadMark::Sending);
    let (x, y) = app.position("grid");
    for _ in 0..4 {
        app.runtime
            .wheel_event(rune::WheelEvent::new(0.0, -1200.0).at(x, y).notch(true));
        app.settle();
    }

    for _ in 0..120 {
        app.runtime.frame(1.0 / 60.0);
    }

    assert!(!app.shows(&grid_spinner(4)));
    assert!(!is_drawing_continuously(&mut app));
    assert_eq!(app.runtime.wake_deadline(), None);
}

#[test]
fn with_reduced_motion_the_ring_stands_still_and_the_app_goes_idle() {
    let mut app = marked_grid();
    app.runtime.set_system_reduced_motion(true);
    app.settle();
    app.settle();

    assert!(app.shows(&grid_spinner(4)));
    assert!(!is_drawing_continuously(&mut app));
    assert_eq!(app.runtime.wake_deadline(), None);
}
