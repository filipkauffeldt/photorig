use cull_core::{Action, ShootingData};
use cull_preview::{FocusArea, FocusPoints};
use tempfile::TempDir;

use super::*;
use crate::shooting_info::{ShootingInfo, tests::jpeg_with_exposure};
use crate::theme::size;

fn folder_with_an_exposure_jpeg() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.jpg"), jpeg_with_exposure(1)).unwrap();
    folder
}

fn open_the_exposure_jpeg(folder: &TempDir) -> Harness {
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });
    app.wait_until("the photo", |state| {
        state.shooting_info.contains_key(&state.records[0].id)
    });
    app
}

fn focused_at(center_x: f32, center_y: f32) -> ShootingInfo {
    ShootingInfo {
        shooting: ShootingData::default(),
        focus: FocusPoints {
            primary: Some(FocusArea {
                center_x,
                center_y,
                width: 0.1,
                height: 0.15,
            }),
            others: vec![FocusArea {
                center_x: center_x + 0.1,
                center_y,
                width: 0.05,
                height: 0.075,
            }],
        },
        ..ShootingInfo::default()
    }
}

fn single_view_of_a_photo_focused_at(center_x: f32, center_y: f32) -> Harness {
    let mut app = synthetic(3);
    app.runtime.update(|state, _| {
        let photo = state.records[0].id;
        state
            .shooting_info
            .insert(photo, focused_at(center_x, center_y));
    });
    app.type_text("e");
    app.wait_until("the picture", |state| {
        state
            .loupe
            .images
            .get(&0)
            .is_some_and(|image| image.textures.screen.size() != (0, 0))
    });
    app
}

fn toggle_the_focus_point(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.apply(Action::ToggleFocusPoint, transaction);
    });
    app.settle();
}

#[test]
fn the_info_panel_lists_exposure_focal_length_and_lens_of_a_jpeg() {
    let folder = folder_with_an_exposure_jpeg();

    let app = open_the_exposure_jpeg(&folder);

    assert!(app.shows_text("1/500  f/4  ISO 1600  \u{2212}0.3"));
    assert!(app.shows_text("35 mm"));
    assert!(app.shows_text("NIKKOR Z 24-70mm f/2.8 S"));
}

#[test]
fn the_histogram_sits_under_the_info_rows_once_it_is_computed() {
    let folder = folder_with_an_exposure_jpeg();
    let mut app = open_the_exposure_jpeg(&folder);

    app.wait_until("the histogram", |state| {
        state.histogram_of(state.records[0].id).is_some()
    });

    let [_, _, _, height] = rect_of(&app, "histogram");
    assert_eq!(height, size::HISTOGRAM);
}

#[test]
fn several_selected_photos_show_no_histogram() {
    let mut app = synthetic(5);
    app.runtime
        .update(|state, _| state.select_several(vec![1, 2]));
    app.settle();

    assert!(!app.shows("histogram"));
}

#[test]
fn the_focus_point_is_hidden_until_it_is_switched_on() {
    let mut app = single_view_of_a_photo_focused_at(0.62, 0.45);
    assert!(!app.shows("focus-point"));

    toggle_the_focus_point(&mut app);

    assert!(app.shows("focus-point"));
    assert!(app.saved_settings().contains("show_focus_point = true"));
    toggle_the_focus_point(&mut app);
    assert!(!app.shows("focus-point"));
}

#[test]
fn the_focus_frame_sits_where_the_camera_focused_in_the_picture() {
    let mut app = single_view_of_a_photo_focused_at(0.75, 0.25);
    toggle_the_focus_point(&mut app);

    let [stage_x, stage_y, stage_width, stage_height] = rect_of(&app, "fitted");
    let [x, y, width, height] = rect_of(&app, "focus-point");

    let centre = (x + width / 2.0, y + height / 2.0);
    assert!(
        centre.0 > stage_x + stage_width / 2.0,
        "right of the middle"
    );
    assert!(centre.1 < stage_y + stage_height / 2.0, "above the middle");
    assert!(
        (width - height).abs() < 1.0,
        "10% of the width by 15% of the height is square"
    );
}

#[test]
fn the_other_active_points_are_drawn_beside_the_focus_point() {
    let mut app = single_view_of_a_photo_focused_at(0.5, 0.5);
    toggle_the_focus_point(&mut app);

    assert!(app.shows("focus-other0"));
}

#[test]
fn a_photo_without_a_known_focus_point_shows_no_frame() {
    let mut app = synthetic(3);
    app.runtime.update(|state, _| {
        let photo = state.records[0].id;
        state.shooting_info.insert(photo, ShootingInfo::default());
    });
    app.type_text("e");
    toggle_the_focus_point(&mut app);

    assert!(!app.shows("focus-point"));
}

#[test]
fn the_settings_switch_turns_the_focus_point_on_and_off() {
    let mut app = synthetic(3);
    assert!(!app.state().settings.general.show_focus_point);

    app.command_key(',');
    app.click("show-focus-point-switch");
    assert!(app.state().settings.general.show_focus_point);
    app.click("show-focus-point-switch");

    assert!(!app.state().settings.general.show_focus_point);
}
