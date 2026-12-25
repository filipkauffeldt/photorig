use std::path::Path;

use photorig_core::Action;
use photorig_meta::{CAMERA_RAW_NAMESPACE, JpegMetadataEmbed, embed_metadata};
use tempfile::TempDir;

use super::focus_peaking::drawn;
use super::zoom::{assert_within_a_pixel, double_click, fraction_at, point_of};
use super::*;
use crate::facts::tests::{exif_tiff, jpeg_taken_with};
use crate::state::canonical;

const PIXEL_SLACK: f32 = 1.5;

struct Photo {
    name: &'static str,
    orientation: u16,
    crop: Option<[f32; 4]>,
}

const LARGE_PICTURE: [u32; 2] = [4000, 3000];

fn folder_with_a_large_picture(crop: [f32; 4]) -> TempDir {
    let [width, height] = LARGE_PICTURE;
    let grey = photorig_preview::RgbaImage {
        width,
        height,
        pixels: [90, 90, 90, 255].repeat((width * height) as usize),
    };
    let without_exif = photorig_preview::encode_jpeg(&grey, 80).unwrap();
    let tiff = exif_tiff("NIKON Z 6", "2026:12:01 10:00:00", 1);
    let mut jpeg = without_exif[..2].to_vec();
    jpeg.extend([0xff, 0xe1]);
    jpeg.extend((tiff.len() as u16 + 8).to_be_bytes());
    jpeg.extend(b"Exif\0\0");
    jpeg.extend(tiff);
    jpeg.extend(&without_exif[2..]);
    let folder = tempfile::tempdir().unwrap();
    write_with_crop(&folder.path().join("a.jpg"), &jpeg, Some(crop), 0.0);
    folder
}

fn folder_of(photos: &[Photo]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for photo in photos {
        let jpeg = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", photo.orientation);
        write_with_crop(&folder.path().join(photo.name), &jpeg, photo.crop, 0.0);
    }
    folder
}

fn write_with_crop(path: &Path, jpeg: &[u8], crop: Option<[f32; 4]>, angle: f32) {
    let Some([left, top, right, bottom]) = crop else {
        std::fs::write(path, jpeg).unwrap();
        return;
    };
    let packet = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:crs="{CAMERA_RAW_NAMESPACE}" crs:HasCrop="True" crs:CropLeft="{left}" crs:CropTop="{top}" crs:CropRight="{right}" crs:CropBottom="{bottom}" crs:CropAngle="{angle}"/></rdf:RDF></x:xmpmeta>"#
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

// The crop as large as the cell of the first photo allows, in its middle.
fn crop_of_aspect_in_the_first_cell(app: &Harness, aspect: f32) -> [f32; 4] {
    let [cell_left, cell_top, cell_width, _] = rect_of(app, "c0");
    let frame_height = app.state().grid_layout().frame_height;
    let width = cell_width.min(frame_height * aspect);
    let height = width / aspect;
    [
        cell_left + (cell_width - width) / 2.0,
        cell_top + (frame_height - height) / 2.0,
        width,
        height,
    ]
}

fn assert_rect(app: &Harness, key: &str, expected: [f32; 4]) {
    let actual = rect_of(app, key);
    for ((actual, expected), side) in actual
        .into_iter()
        .zip(expected)
        .zip(["left", "top", "width", "height"])
    {
        assert_close(actual, expected, &format!("{key} {side}"));
    }
}

fn aspect_of(app: &Harness, key: &str) -> f32 {
    let [_, _, width, height] = rect_of(app, key);
    width / height
}

fn single_view_of(folder: &TempDir, cropped: usize) -> Harness {
    let mut app = open_with_crops_read(folder, cropped);
    app.type_text("e");
    app.wait_for_the_shown_picture();
    app
}

fn off_middle_of(app: &Harness, key: &str) -> (f32, f32) {
    point_of(rect_of(app, key), (0.8, 0.3))
}

#[test]
fn only_photos_with_a_crop_are_cropped_in_the_grid() {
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

    let cropped = index_of(&app, "b.jpg");
    assert!(app.shows(&format!("crop{cropped}")));
    assert!(!app.shows(&format!("crop{}", index_of(&app, "c.jpg"))));
}

#[test]
fn a_crop_is_not_applied_until_the_thumbnail_has_decoded() {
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
    let mut app = open_with_crops_read(&folder, 1);

    app.runtime.update(|state, _| {
        state.loader.hold_thumbnail_decodes();
        state.thumbnails = Default::default();
    });
    app.wait_until("the cells to offer their thumbnails", |state| {
        (0..state.photos.image_count()).all(|index| state.thumbnails.peek(index).is_some())
    });
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();

    assert_eq!(crops_shown(app.state()), 1);
    assert!(!app.shows("crop1"));

    app.runtime
        .update(|state, _| state.loader.release_thumbnail_decodes());
    app.wait_for_the_decoded_thumbnails();
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();

    assert!(app.shows("crop1"));
}

#[test]
fn a_cropped_photo_is_shown_as_the_cropped_picture_in_its_own_shape() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 1,
        crop: Some([0.25, 0.2, 0.75, 0.6]),
    }]);
    let app = open_with_crops_read(&folder, 1);
    let shown = crop_of_aspect_in_the_first_cell(&app, (0.5 * 48.0) / (0.4 * 32.0));
    let [left, top, width, height] = shown;
    let (picture_width, picture_height) = (width / 0.5, height / 0.4);

    assert_rect(&app, "crop0", shown);
    assert_rect(
        &app,
        "crop0-picture",
        [
            left - 0.25 * picture_width,
            top - 0.2 * picture_height,
            picture_width,
            picture_height,
        ],
    );
}

#[test]
fn a_crop_of_a_photo_shot_upright_follows_its_orientation() {
    let folder = folder_of(&[Photo {
        name: "a.jpg",
        orientation: 6,
        crop: Some([0.5, 0.0, 1.0, 1.0]),
    }]);
    let app = open_with_crops_read(&folder, 1);
    let shown = crop_of_aspect_in_the_first_cell(&app, 32.0 / 24.0);
    let [left, top, width, height] = shown;

    assert_rect(&app, "crop0", shown);
    assert_rect(
        &app,
        "crop0-picture",
        [left, top - height, width, 2.0 * height],
    );
}

#[test]
fn a_straightened_crop_stands_upright_with_the_picture_turned_behind_it() {
    let folder = tempfile::tempdir().unwrap();
    let jpeg = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1);
    let angle = 10.0_f32;
    let (sin, cos) = angle.to_radians().sin_cos();
    // A 24 x 16 crop whose middle is 6 right of and 2 above the middle of the 48 x 32 picture.
    let corner = |x: f32, y: f32| (30.0 + x * cos - y * sin, 14.0 + x * sin + y * cos);
    let ((left, top), (right, bottom)) = (corner(-12.0, -8.0), corner(12.0, 8.0));
    let crop = [left / 48.0, top / 32.0, right / 48.0, bottom / 32.0];
    write_with_crop(&folder.path().join("a.jpg"), &jpeg, Some(crop), angle);
    let mut app = single_view_of(&folder, 1);

    let [left, top, width, height] = rect_of(&app, "stage-crop");
    assert!((width / height - 1.5).abs() < 0.01);
    let scale = width / 24.0;
    let turned_offset = (6.0 * cos - 2.0 * sin, -6.0 * sin - 2.0 * cos);
    let [picture_left, picture_top, picture_width, picture_height] =
        rect_of(&app, "stage-crop-picture");
    assert_close(
        picture_left + picture_width / 2.0,
        left + width / 2.0 - turned_offset.0 * scale,
        "picture middle across",
    );
    assert_close(
        picture_top + picture_height / 2.0,
        top + height / 2.0 - turned_offset.1 * scale,
        "picture middle down",
    );
    let [cosine, _, sine, ..] = drawn(&mut app, "picture").pop().unwrap().transforms[0];
    assert!((sine.atan2(cosine).to_degrees() + angle).abs() < 0.01);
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

    assert!(!app.shows("crop0") && !app.shows("crop0-picture"));
    assert!(!app.shows("crop-mark0"));
    assert!(app.saved_settings().contains("show_crop = false"));
}

#[test]
fn the_show_crop_switch_in_settings_hides_and_shows_the_crop() {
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
fn single_view_the_filmstrip_and_compare_take_the_shape_of_the_crop() {
    let crop = Some([0.0, 0.0, 0.75, 1.0]);
    let folder = folder_of(&[
        Photo {
            name: "a.jpg",
            orientation: 1,
            crop,
        },
        Photo {
            name: "b.jpg",
            orientation: 1,
            crop,
        },
    ]);
    let mut app = single_view_of(&folder, 2);
    let cropped_aspect = (0.75 * 48.0) / 32.0;

    for key in ["stage-crop", "strip-crop0", "strip-crop1", "strip-picture1"] {
        assert!(
            (aspect_of(&app, key) - cropped_aspect).abs() < 0.05,
            "{key}"
        );
    }
    app.press(Key::Escape);
    app.key_with(Key::Right, shift());
    app.type_text("v");
    app.wait_until("both panes", |state| state.loupe.images.len() == 2);
    app.settle();
    for key in ["pane-crop0", "pane-crop1"] {
        assert!(
            (aspect_of(&app, key) - cropped_aspect).abs() < 0.05,
            "{key}"
        );
    }
}

#[test]
fn a_double_click_on_a_crop_zooms_into_the_picture_at_the_clicked_point() {
    let folder = folder_with_a_large_picture([0.3, 0.3, 0.7, 0.7]);
    let mut app = single_view_of(&folder, 1);
    let pointer = off_middle_of(&app, "stage-crop");
    let pointed = fraction_at(rect_of(&app, "stage-crop-picture"), pointer);

    double_click(&mut app, pointer);

    assert_eq!(app.state().browsing.zoomed_level(), Some(1.0));
    assert_within_a_pixel(point_of(rect_of(&app, "zoomed-picture"), pointed), pointer);
}

#[test]
fn zooming_by_key_without_a_focus_point_opens_on_the_middle_of_the_crop() {
    let folder = folder_with_a_large_picture([0.4, 0.4, 0.8, 0.8]);
    let mut app = single_view_of(&folder, 1);

    app.type_text("z");

    let [left, top, width, height] = rect_of(&app, "stage");
    assert_within_a_pixel(
        point_of(rect_of(&app, "zoomed-picture"), (0.6, 0.6)),
        (left + width / 2.0, top + height / 2.0),
    );
}

#[test]
fn a_small_crop_is_drawn_from_the_pixels_of_the_file_until_it_is_no_longer_shown() {
    let folder = folder_with_a_large_picture([0.25, 0.25, 0.5, 0.5]);
    let mut app = single_view_of(&folder, 1);

    app.wait_until("the pixels of the crop", |state| {
        state.loupe.images[&0].detail.is_some()
    });
    app.settle();
    assert!(app.shows("detail0"));

    app.runtime.update(|state, transaction| {
        state.apply(Action::ToggleShowCrop, transaction);
    });
    app.wait_until("the crop's pixels to be let go", |state| {
        state.loupe.images[&0].detail.is_none()
    });
    assert!(!app.shows("detail0"));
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
fn the_crop_belongs_to_the_photo_whose_file_has_it_whatever_the_order() {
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
