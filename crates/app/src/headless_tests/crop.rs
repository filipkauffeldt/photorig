use std::path::Path;

use photorig_core::Action;
use photorig_meta::{CAMERA_RAW_NAMESPACE, JpegMetadataEmbed, embed_metadata};
use tempfile::TempDir;

use super::*;
use crate::facts::tests::jpeg_taken_with;
use crate::state::canonical;

const PICTURE_ASPECT_OF_THE_TEST_JPEGS: f32 = 48.0 / 32.0;
const PIXEL_SLACK: f32 = 1.5;

struct Photo {
    name: &'static str,
    orientation: u16,
    crop: Option<[f32; 4]>,
}

fn folder_of(photos: &[Photo]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for photo in photos {
        let jpeg = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", photo.orientation);
        write_with_crop(&folder.path().join(photo.name), &jpeg, photo.crop);
    }
    folder
}

fn write_with_crop(path: &Path, jpeg: &[u8], crop: Option<[f32; 4]>) {
    let Some([left, top, right, bottom]) = crop else {
        std::fs::write(path, jpeg).unwrap();
        return;
    };
    let packet = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:crs="{CAMERA_RAW_NAMESPACE}" crs:HasCrop="True" crs:CropLeft="{left}" crs:CropTop="{top}" crs:CropRight="{right}" crs:CropBottom="{bottom}" crs:CropAngle="0"/></rdf:RDF></x:xmpmeta>"#
    );
    let embed = JpegMetadataEmbed {
        xmp_packet: packet.into_bytes(),
        iim_block: Vec::new(),
    };
    let mut embedded = Vec::new();
    embed_metadata(jpeg, &mut embedded, &embed).unwrap();
    std::fs::write(path, embedded).unwrap();
}

fn open_with_crops_read(folder: &TempDir, cropped: usize) -> Harness {
    let mut app = open(folder);
    app.wait_until("the crops", |state| crops_shown(state) == cropped);
    app.wait_for_the_decoded_thumbnails();
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();
    app
}

fn crops_shown(state: &State) -> usize {
    (0..state.photos.image_count())
        .filter(|&index| state.photos.crop_of(index).is_some())
        .count()
}

fn index_of(app: &Harness, name: &str) -> usize {
    (0..app.state().photos.image_count())
        .find(|&index| app.state().photos.image_name(index) == name)
        .unwrap()
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= PIXEL_SLACK,
        "{what}: {actual} != {expected}"
    );
}

fn picture_in_a_cell(app: &Harness, aspect: f32) -> (f32, f32) {
    let layout = app.state().grid_layout();
    let width = layout.cell_width.min(layout.frame_height * aspect).floor();
    (width, (width / aspect).floor())
}

#[test]
fn only_photos_with_a_crop_get_an_outline_in_the_grid() {
    let folder = folder_of(&[
        Photo {
            name: "a.jpg",
            orientation: 1,
            crop: Some([0.25, 0.25, 0.75, 0.75]),
        },
        Photo {
            name: "b.jpg",
            orientation: 1,
            crop: None,
        },
    ]);

    let app = open_with_crops_read(&folder, 1);

    assert!(app.shows("crop0") && !app.shows("crop1"));
}

#[test]
fn a_cropped_photo_keeps_its_crop_when_the_photo_before_it_moves_out() {
    let folder = folder_of(&[
        Photo {
            name: "a.jpg",
            orientation: 1,
            crop: None,
        },
        Photo {
            name: "b.jpg",
            orientation: 1,
            crop: Some([0.1, 0.2, 0.6, 0.7]),
        },
        Photo {
            name: "c.jpg",
            orientation: 1,
            crop: None,
        },
    ]);
    let elsewhere = tempfile::tempdir().unwrap();
    let mut app = open_with_crops_read(&folder, 1);

    app.click("c0");
    app.runtime.update(|state, _| {
        state.move_selection_to(&canonical(elsewhere.path()));
    });
    app.wait_for_the_file_operation();
    app.wait_for_the_decoded_thumbnails();
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();

    assert_eq!(index_of(&app, "b.jpg"), 0);
    assert!(app.shows("crop0"));
    assert!(!app.shows("crop1"));
}

#[test]
fn the_outline_is_not_drawn_until_the_thumbnail_has_decoded() {
    let folder = folder_of(&[
        Photo {
            name: "a.jpg",
            orientation: 1,
            crop: None,
        },
        Photo {
            name: "b.jpg",
            orientation: 1,
            crop: Some([0.1, 0.2, 0.6, 0.7]),
        },
        Photo {
            name: "c.jpg",
            orientation: 1,
            crop: None,
        },
    ]);
    let elsewhere = tempfile::tempdir().unwrap();
    let mut app = open_with_crops_read(&folder, 1);

    app.click("c0");
    app.runtime.update(|state, transaction| {
        state.move_selection_to(&canonical(elsewhere.path()));
        state.finish_the_file_operation_in_place(transaction);
        state.loader.hold_thumbnail_decodes();
    });
    app.wait_until("the reloaded photos to offer their thumbnails", |state| {
        (0..state.photos.image_count()).all(|index| state.thumbnails.peek(index).is_some())
    });
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();

    assert_eq!(index_of(&app, "b.jpg"), 0);
    assert_eq!(crops_shown(app.state()), 1);
    assert!(!app.shows("crop0"));

    app.runtime
        .update(|state, _| state.loader.release_thumbnail_decodes());
    app.wait_for_the_decoded_thumbnails();
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();

    assert!(app.shows("crop0"));
}

#[test]
fn a_landscape_crop_is_drawn_over_the_matching_part_of_the_thumbnail() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 1,
        crop: Some([0.25, 0.2, 0.75, 0.6]),
    }]);
    let app = open_with_crops_read(&folder, 1);
    let (picture_width, picture_height) = picture_in_a_cell(&app, PICTURE_ASPECT_OF_THE_TEST_JPEGS);
    let [cell_left, cell_top, cell_width, _] = rect_of(&app, "c0");
    let picture_left = cell_left + (cell_width - picture_width) / 2.0;
    let frame_height = app.state().grid_layout().frame_height;
    let picture_top = cell_top + (frame_height - picture_height) / 2.0;

    let [left, top, width, height] = rect_of(&app, "crop0");

    assert_close(left, picture_left + 0.25 * picture_width, "left");
    assert_close(top, picture_top + 0.2 * picture_height, "top");
    assert_close(width, 0.5 * picture_width, "width");
    assert_close(height, 0.4 * picture_height, "height");
}

#[test]
fn a_crop_of_a_photo_shot_upright_follows_its_orientation() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 6,
        crop: Some([0.5, 0.0, 1.0, 1.0]),
    }]);
    let app = open_with_crops_read(&folder, 1);
    let (picture_width, picture_height) =
        picture_in_a_cell(&app, 1.0 / PICTURE_ASPECT_OF_THE_TEST_JPEGS);

    let [_, top, width, height] = rect_of(&app, "crop0");
    let [_, cell_top, _, _] = rect_of(&app, "c0");
    let frame_height = app.state().grid_layout().frame_height;
    let picture_top = cell_top + (frame_height - picture_height) / 2.0;

    assert_close(width, picture_width, "width");
    assert_close(height, picture_height / 2.0, "height");
    assert_close(top, picture_top + picture_height / 2.0, "top");
}

#[test]
fn turning_a_photo_turns_its_crop_with_it() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 1,
        crop: Some([0.0, 0.0, 0.5, 1.0]),
    }]);
    let mut app = open_with_crops_read(&folder, 1);
    let [_, _, upright_width, upright_height] = rect_of(&app, "crop0");
    assert!((upright_width / upright_height - 24.0 / 32.0).abs() < 0.05);

    app.runtime.update(|state, transaction| {
        state.apply(Action::RotateRight, transaction);
    });
    app.settle();

    let [_, _, width, height] = rect_of(&app, "crop0");
    assert!((width / height - 32.0 / 24.0).abs() < 0.05);
}

#[test]
fn showing_the_crop_is_a_setting_that_starts_on_and_is_remembered() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 1,
        crop: Some([0.25, 0.25, 0.75, 0.75]),
    }]);
    let mut app = open_with_crops_read(&folder, 1);
    assert!(app.state().settings.general.show_crop);

    app.runtime.update(|state, transaction| {
        state.apply(Action::ToggleShowCrop, transaction);
    });
    app.settle();

    assert!(!app.shows("crop0"));
    assert!(app.saved_settings().contains("show_crop = false"));
}

#[test]
fn the_show_crop_switch_in_settings_hides_and_shows_the_outlines() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 1,
        crop: Some([0.25, 0.25, 0.75, 0.75]),
    }]);
    let mut app = open_with_crops_read(&folder, 1);

    app.command_key(',');
    app.click("show-crop-switch");
    assert!(!app.state().settings.general.show_crop);
    app.click("close-settings");
    assert!(!app.shows("crop0"));

    app.command_key(',');
    app.click("show-crop-switch");
    app.click("close-settings");
    assert!(app.shows("crop0"));
}

#[test]
fn single_view_draws_the_crop_on_the_stage_and_on_the_filmstrip_frames() {
    let folder = folder_of(&[
        Photo {
            name: "a.jpg",
            orientation: 1,
            crop: Some([0.25, 0.25, 0.75, 0.75]),
        },
        Photo {
            name: "b.jpg",
            orientation: 1,
            crop: Some([0.1, 0.1, 0.5, 0.5]),
        },
    ]);
    let mut app = open_with_crops_read(&folder, 2);

    app.type_text("e");
    app.wait_for_the_shown_picture();

    assert!(app.shows("stage-crop"));
    assert!(app.shows("strip-crop0") && app.shows("strip-crop1"));
}

#[test]
fn zooming_to_actual_size_leaves_the_crop_out() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 1,
        crop: Some([0.25, 0.25, 0.75, 0.75]),
    }]);
    let mut app = open_with_crops_read(&folder, 1);
    app.type_text("e");
    app.wait_for_the_shown_picture();
    app.type_text("z");

    assert!(app.shows("zoomed-picture"));
    assert!(!app.shows("stage-crop"));
}

#[test]
fn the_outline_belongs_to_the_photo_whose_file_has_the_crop_whatever_the_order() {
    let folder = folder_of(&[
        Photo {
            name: "b.jpg",
            orientation: 1,
            crop: None,
        },
        Photo {
            name: "a.jpg",
            orientation: 1,
            crop: Some([0.2, 0.2, 0.8, 0.8]),
        },
    ]);
    let app = open_with_crops_read(&folder, 1);

    assert!(app.shows(&format!("crop{}", index_of(&app, "a.jpg"))));
}
