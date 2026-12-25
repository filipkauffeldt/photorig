use photorig_core::Action;
use photorig_meta::{Crop, PhotoMetadata, read_photo_metadata};
use rune::{Cursor, Key, Mods};
use tempfile::TempDir;

use super::metadata::{caption, captioned_folder};
use super::videos::movie_of;
use super::zoom::grey_jpeg;
use super::*;
use crate::crop_picture::tests::{dng_with_preview, dng_with_the_wide_crop_cut_into_its_preview};
use crate::crop_shape::{CropShape, LastShape};

fn one_jpeg() -> TempDir {
    photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")])
}

fn open_the_tool(folder: &TempDir) -> Harness {
    let mut app = open(folder);
    app.wait_for_the_current_fields();
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
    app
}

fn drag_from(app: &mut Harness, (x, y): (f32, f32), [right, down]: [f32; 2]) {
    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.settle();
    app.runtime.pointer_move(x + right, y + down);
    app.settle();
    app.runtime.pointer_up(x + right, y + down);
    app.settle();
}

fn draw_a_frame(app: &mut Harness) {
    let middle = app.position("crop-frame");
    drag_from(app, middle, [120.0, 80.0]);
}

fn written_crop(app: &mut Harness, folder: &TempDir) -> Option<Crop> {
    app.runtime.state.metadata.wait_for_saves();
    read_photo_metadata(&folder.path().join("a.jpg"))
        .unwrap()
        .crop
        .stated_crop()
}

fn cut_size(app: &Harness) -> [u32; 2] {
    app.state()
        .crop_tool()
        .expect("the tool is open")
        .cut_size()
}

#[test]
fn a_frame_drawn_on_the_picture_is_kept_by_enter_and_removed_by_reset() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);

    draw_a_frame(&mut app);
    app.press(Key::Enter);

    assert!(app.state().crop_tool().is_none());
    let crop = written_crop(&mut app, &folder).expect("a crop was written");
    assert!((crop.left - 0.5).abs() < 0.02 && (crop.top - 0.5).abs() < 0.02);
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
    app.click("crop-reset");
    app.click("crop-done");
    assert_eq!(written_crop(&mut app, &folder), None);
}

#[test]
fn escape_drops_what_was_drawn() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);

    draw_a_frame(&mut app);
    app.press(Key::Escape);

    assert!(app.state().crop_tool().is_none());
    assert_eq!(written_crop(&mut app, &folder), None);
}

#[test]
fn alt_c_opens_the_tool_from_a_caption_where_plain_c_is_typed() {
    let folder = captioned_folder(&[]);
    let mut app = open(&folder);
    app.command_key('i');
    app.type_text("c");
    type_shifted(&mut app, "C");
    assert!(app.state().crop_tool().is_none());
    assert!(!app.shows_text("No crop to copy"));

    app.key_with(
        Key::Text("c".into()),
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());

    assert_eq!(app.state().focused_field(), None);
    app.wait_for_the_current_fields();
    assert_eq!(caption(&app), "cC");
    app.press(Key::Escape);
    assert!(app.state().crop_tool().is_none());
}

#[test]
fn the_angle_follows_arrow_keys_on_its_slider_and_a_double_click_levels_it() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);

    app.click("crop-angle");
    app.press(Key::Right);
    let turned = app.state().crop_tool().unwrap().turn();
    assert!(turned > 0.0, "{turned}");
    app.click("crop-angle");
    app.click("crop-angle");

    assert_eq!(app.state().crop_tool().unwrap().turn(), 0.0);
}

#[test]
fn a_typed_ratio_is_applied_and_listed_and_nonsense_stays_in_the_field() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);

    app.click("crop-shape-select-trigger");
    app.click_text("Custom…");
    app.type_text("0:5");
    app.press(Key::Enter);
    assert!(app.shows("crop-ratio"));
    assert!(app.state().settings.general.crop.saved_ratios().is_empty());
    app.press(Key::Escape);
    app.click("crop-shape-select-trigger");
    app.click_text("Custom…");
    app.type_text("2:1");
    app.press(Key::Enter);

    assert!(!app.shows("crop-ratio"));
    let [width, height] = cut_size(&app);
    assert_eq!(width, height * 2);
    assert_eq!(app.state().settings.general.crop.saved_ratios().len(), 1);
    app.click("crop-remove-ratio");
    assert!(app.state().settings.general.crop.saved_ratios().is_empty());
}

#[test]
fn a_photo_which_the_filter_takes_away_keeps_its_crop_and_closes_the_tool() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ]);
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    app.type_text("3");
    app.press(Key::Right);
    app.type_text("3");
    app.press(Key::Left);
    app.runtime.update(|state, transaction| {
        state.apply(Action::ShowRatedOnly, transaction);
    });
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
    draw_a_frame(&mut app);

    app.type_text("0");

    assert!(!app.state().cropping.is_active());
    assert!(written_crop(&mut app, &folder).is_some());
}

#[test]
fn auto_advance_after_a_rating_keeps_the_crop_and_closes_the_tool() {
    let folder = two_jpegs();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    app.runtime.update(|state, transaction| {
        state.apply(Action::ToggleAutoAdvance, transaction);
    });
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
    draw_a_frame(&mut app);

    app.type_text("3");

    assert!(!app.state().cropping.is_active());
    assert!(written_crop(&mut app, &folder).is_some());
}

#[test]
fn enter_keeps_the_crop_after_the_bar_was_used_with_the_pointer() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);
    app.click("crop-shape-select-trigger");
    app.click_text("1:1");
    app.click("crop-swap");

    app.press(Key::Enter);

    assert!(app.state().crop_tool().is_none());
    assert!(written_crop(&mut app, &folder).is_some());
}

fn two_jpegs() -> TempDir {
    photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ])
}

fn crop_of_named(app: &Harness, name: &str) -> Option<Crop> {
    app.state().photos.crop_of(index_of_named_photo(app, name))
}

#[test]
fn c_on_several_selected_photos_crops_only_the_current_one() {
    let folder = two_jpegs();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    app.key_with(Key::Right, shift());
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());

    draw_a_frame(&mut app);
    app.press(Key::Enter);

    assert!(crop_of_named(&app, "b.jpg").is_some());
    assert_eq!(crop_of_named(&app, "a.jpg"), None);
}

#[test]
fn a_click_on_another_photo_keeps_the_crop() {
    let folder = two_jpegs();
    let mut app = open_the_tool(&folder);
    draw_a_frame(&mut app);

    app.click("strip-picture1");

    assert!(app.state().crop_tool().is_none());
    assert!(written_crop(&mut app, &folder).is_some());
}

#[test]
fn opening_the_upload_dialog_keeps_the_crop_on_screen_first() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);
    draw_a_frame(&mut app);

    app.command_key('u');

    assert!(!app.state().cropping.is_active());
    assert!(crop_of_named(&app, "a.jpg").is_some());
}

#[test]
fn a_crop_which_cannot_be_saved_says_so() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);
    draw_a_frame(&mut app);
    std::fs::write(folder.path().join("a.jpg"), b"no jpeg any more").unwrap();

    app.press(Key::Enter);
    app.runtime.state.metadata.wait_for_saves();
    app.settle();

    assert!(app.shows_text("Metadata not saved: a.jpg"));
}

fn dng_and_jpeg() -> TempDir {
    let folder = photo_folder(&[]);
    let dng = dng_with_preview(folder.path(), (600, 400));
    std::fs::write(folder.path().join("a.jpg"), grey_jpeg(600, 400)).unwrap();
    // why: a photo without a capture time keeps the folder's capture facts from settling
    let mut taken = PhotoMetadata::default();
    taken.fields.date_created = Some("2026-12-01T10:00:00".into());
    photorig_meta::write_photo_metadata(&dng, &taken).unwrap();
    folder
}

fn crops_in_the_pair(app: &mut Harness, folder: &TempDir) -> [Option<Crop>; 2] {
    app.runtime.state.metadata.wait_for_saves();
    ["a.DNG", "a.jpg"].map(|name| {
        let metadata = read_photo_metadata(&folder.path().join(name)).unwrap();
        metadata.crop.stated_crop()
    })
}

#[test]
fn a_crop_of_a_dng_is_written_into_it_and_into_the_jpeg_beside_it() {
    let folder = dng_and_jpeg();
    let mut app = open_the_tool(&folder);
    draw_a_frame(&mut app);
    app.press(Key::Enter);

    let [dng, jpeg] = crops_in_the_pair(&mut app, &folder);
    assert!(dng.is_some());
    assert_eq!(dng, jpeg);
    assert!(!folder.path().join("a.xmp").exists());

    let mut app = open_listed_folder(&folder, 1);
    app.wait_until("the written crop", |state| {
        state.photos.crop_of(0).is_some()
    });
}

#[test]
fn c_on_a_dng_whose_preview_is_already_cropped_says_so() {
    let folder = tempfile::tempdir().unwrap();
    dng_with_the_wide_crop_cut_into_its_preview(folder.path());
    let mut app = open_listed_folder(&folder, 1);

    app.type_text("c");

    app.wait_until("the refusal", |state| !state.cropping.is_active());
    assert!(app.shows_text("Can't crop: this preview is already cropped"));
}

#[test]
fn a_video_has_no_picture_to_crop_by_key_or_by_menu() {
    let folder = one_jpeg();
    std::fs::write(folder.path().join("clip.MOV"), movie_of(75)).unwrap();
    let mut app = open_listed_folder(&folder, 2);
    let crop_is_offered_for = |app: &mut Harness, name: &str| {
        let index = (0..2).find(|&index| app.state().photos.image_name(index) == name);
        app.runtime.update(|state, transaction| {
            let pointer = rune::PointerPress { x: 420.0, y: 150.0 };
            state.open_photo_menu(index.unwrap(), pointer, transaction);
        });
        app.settle();
        let is_offered = !app.is_disabled("menu-crop");
        app.press(Key::Escape);
        is_offered
    };

    assert!(crop_is_offered_for(&mut app, "a.jpg"));
    assert!(!crop_is_offered_for(&mut app, "clip.MOV"));
    app.type_text("c");

    assert!(app.shows_text("No picture to crop"));
    assert!(!app.state().cropping.is_active());
}

#[test]
fn the_shape_used_last_survives_a_restart_outside_the_settings_file() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);
    app.click("crop-shape-select-trigger");
    app.click_text("Custom…");
    app.type_text("2:1");
    app.press(Key::Enter);
    app.click("crop-swap");
    app.press(Key::Escape);

    let mut app = restart(app);
    app.wait_for_the_current_fields();
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());

    let restored = app
        .state()
        .crop_tool()
        .unwrap()
        .shape_to_start_the_next_with();
    let typed_and_swapped = LastShape {
        shape: CropShape::from("2:1".to_owned()),
        swapped: true,
    };
    assert_eq!(restored, typed_and_swapped);
    let settings = app.saved_settings();
    assert!(settings.contains("2:1"), "{settings}");
    assert!(!settings.contains("swapped"), "{settings}");
}

#[test]
fn the_bar_fits_a_small_window() {
    let folder = one_jpeg();
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), (800.0, 600.0));
    app.wait_for_the_capture_facts();
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());

    for key in ["crop-shape", "crop-swap", "crop-angle", "crop-done"] {
        let [x, y, width, height] = rect_of(&app, key);
        assert!(
            x >= 0.0 && y >= 0.0 && x + width <= 800.0 && y + height <= 600.0,
            "{key} {x},{y} {width}×{height}"
        );
    }
}

#[test]
fn a_kept_crop_shows_at_once_in_single_view_the_strip_and_the_grid() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);

    draw_a_frame(&mut app);
    app.press(Key::Enter);

    let [_, _, window, _] = rect_of(&app, "stage-crop");
    let [_, _, picture, _] = rect_of(&app, "stage-crop-picture");
    assert!(picture > 1.5 * window, "{picture} behind {window}");
    let is_spoken_as_cropped = |app: &Harness| {
        let elements = app.runtime.elements();
        (elements.iter()).any(|element| element.label.as_deref() == Some("a.jpg, cropped"))
    };
    assert!(app.shows("strip-crop0") && app.shows("strip-crop-mark0"));
    assert!(is_spoken_as_cropped(&app));
    app.press(Key::Escape);
    assert!(app.shows("crop0") && app.shows("crop-mark0"));
    assert!(is_spoken_as_cropped(&app));
    app.command_key('z');
    assert!(!app.shows("crop0") && !app.shows("crop-mark0"));
    assert!(!is_spoken_as_cropped(&app));
}

#[test]
fn outside_the_frame_the_cursor_is_an_image_for_the_whole_turning_drag() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);
    let [left, top, _, _] = rect_of(&app, "crop-stage");
    let outside = (left + 8.0, top + 8.0);
    let inside = app.position("crop-frame");
    let shows_an_image = |app: &Harness| matches!(app.runtime.cursor(), Cursor::Image(_));

    app.runtime.pointer_move(inside.0, inside.1);
    app.settle();
    assert!(!shows_an_image(&app));
    app.runtime.pointer_move(outside.0, outside.1);
    app.settle();
    assert!(shows_an_image(&app));
    app.runtime.pointer_down(outside.0, outside.1);
    app.runtime.pointer_move(inside.0, inside.1);
    app.settle();
    assert!(shows_an_image(&app));
    app.runtime.pointer_up(inside.0, inside.1);
    app.settle();

    assert!(!shows_an_image(&app));
}

#[test]
fn each_side_and_corner_outside_the_frame_has_its_own_turning_cursor() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);
    let [left, top, width, height] = rect_of(&app, "crop-stage");
    let (middle_x, middle_y) = app.position("crop-frame");
    let across = [left + 4.0, middle_x, left + width - 4.0];
    let down = [top + 4.0, middle_y, top + height - 4.0];

    let mut seen = Vec::new();
    for (x, y) in across.into_iter().flat_map(|x| down.map(|y| (x, y))) {
        app.runtime.pointer_move(x, y);
        app.settle();
        let cursor = app.runtime.cursor();
        assert!(
            !seen.contains(&cursor),
            "the cursor at {x}, {y} is a repeat"
        );
        assert_eq!(
            matches!(cursor, Cursor::Image(_)),
            (x, y) != (middle_x, middle_y)
        );
        seen.push(cursor);
    }
}

fn turn_of(app: &Harness) -> f32 {
    app.state().crop_tool().expect("the tool is open").turn()
}

#[test]
fn a_drag_round_the_frame_turns_as_far_from_every_side_and_corner() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);
    let [_, _, width, height] = rect_of(&app, "crop-stage");
    let (middle_x, middle_y) = app.position("crop-frame");
    let (reach_x, reach_y) = (width / 2.0 - 4.0, height / 2.0 - 4.0);

    let around = [
        (-1, -1),
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
    ];
    for (step, (across, down)) in around.into_iter().enumerate() {
        let turned: f32 = if step % 2 == 0 { 10.0 } else { -10.0 };
        let (sin, cos) = turned.to_radians().sin_cos();
        let (x, y) = (across as f32 * reach_x, down as f32 * reach_y);
        let before = turn_of(&app);

        app.runtime.pointer_down(middle_x + x, middle_y + y);
        let end = (middle_x + x * cos - y * sin, middle_y + x * sin + y * cos);
        app.runtime.pointer_move(end.0, end.1);
        app.runtime.pointer_up(end.0, end.1);
        app.settle();

        let actual = turn_of(&app) - before;
        assert!((actual - turned).abs() < 0.11, "{across}, {down}: {actual}");
    }
}

#[test]
fn a_typed_angle_turns_the_picture_and_enter_or_escape_leaves_only_the_field() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);

    for (typed, turned) in [("-3.4", -3.4), ("2,5", 2.5), ("60", 45.0), ("x", 45.0)] {
        app.click("crop-angle-field");
        app.command_key('a');
        app.type_text(typed);
        app.press(Key::Enter);
        assert_eq!(turn_of(&app), turned, "{typed}");
    }
    app.click("crop-angle-field");
    app.press(Key::Escape);
    assert_eq!(turn_of(&app), 45.0);
    app.press(Key::Enter);

    assert!(app.state().crop_tool().is_none());
    let crop = written_crop(&mut app, &folder).expect("a crop was written");
    assert_eq!(crop.angle_degrees.abs(), 45.0);
}

#[test]
fn done_keeps_an_angle_which_is_still_being_typed() {
    let folder = one_jpeg();
    let mut app = open_the_tool(&folder);

    app.click("crop-angle-field");
    app.command_key('a');
    app.type_text("7");
    app.click("crop-done");

    let crop = written_crop(&mut app, &folder).expect("a crop was written");
    assert_eq!(crop.angle_degrees.abs(), 7.0);
}

fn type_shifted(app: &mut Harness, letter: &str) {
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    app.key_with(Key::Text(letter.into()), shift);
}

fn wait_for_the_copy(app: &mut Harness) {
    app.wait_until("the copy", |state| {
        (state.notices.toast()).is_some_and(|toast| toast.message == "Copied crop")
    });
}

fn leave_the_tool_and_paste_on_the_next_photo(app: &mut Harness) -> Crop {
    app.press(Key::Escape);
    app.press(Key::Right);
    type_shifted(app, "V");
    app.wait_until("the paste", |state| state.photos.crop_of(1).is_some());
    app.state().photos.crop_of(1).expect("a crop was pasted")
}

#[test]
fn the_bars_copy_takes_the_frame_as_drawn_and_leaves_the_tool_open() {
    let folder = two_jpegs();
    let mut app = open_the_tool(&folder);
    draw_a_frame(&mut app);
    type_shifted(&mut app, "V");
    assert!(app.shows_text("No crop copied"));
    assert!(!app.shows("crop-paste"));

    app.click("crop-copy");
    wait_for_the_copy(&mut app);

    assert!(app.shows("crop-paste"));
    assert!(app.state().crop_tool().is_some());
    assert_eq!(written_crop(&mut app, &folder), None);
    let pasted = leave_the_tool_and_paste_on_the_next_photo(&mut app);
    assert!((pasted.left - 0.5).abs() < 0.02 && (pasted.top - 0.5).abs() < 0.02);
    assert_eq!(app.state().photos.crop_of(0), None);
}

#[test]
fn shift_c_in_the_tool_finds_no_crop_in_the_whole_picture_until_it_is_straightened() {
    let folder = two_jpegs();
    let mut app = open_the_tool(&folder);

    type_shifted(&mut app, "C");
    assert!(app.shows_text("No crop to copy"));
    app.click("crop-angle-field");
    app.command_key('a');
    app.type_text("7");
    app.press(Key::Enter);
    type_shifted(&mut app, "C");

    assert!(app.state().crop_tool().is_some());
    let pasted = leave_the_tool_and_paste_on_the_next_photo(&mut app);
    assert_eq!(pasted.angle_degrees.abs(), 7.0);
}

fn open_the_tool_on_the_next_photo(app: &mut Harness) {
    app.press(Key::Right);
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
}

#[test]
fn a_crop_pasted_in_the_tool_is_on_the_frame_until_enter_keeps_it() {
    let folder = two_jpegs();
    let mut app = open_the_tool(&folder);
    draw_a_frame(&mut app);
    app.click("crop-angle-field");
    app.command_key('a');
    app.type_text("5");
    app.press(Key::Enter);
    let (copied_size, copied_turn) = (cut_size(&app), turn_of(&app));
    type_shifted(&mut app, "C");
    wait_for_the_copy(&mut app);
    app.press(Key::Escape);
    open_the_tool_on_the_next_photo(&mut app);

    type_shifted(&mut app, "V");
    assert_eq!((cut_size(&app), turn_of(&app)), (copied_size, copied_turn));
    app.press(Key::Escape);
    assert_eq!(app.state().photos.crop_of(1), None);
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
    app.click("crop-paste");
    assert_eq!(app.state().photos.crop_of(1), None);
    app.press(Key::Enter);

    let kept = app.state().photos.crop_of(1).expect("the pasted crop");
    assert_eq!(kept.angle_degrees.abs(), 5.0);
    app.command_key('a');
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
    let first = app.position("s0");
    app.runtime.secondary_down(first.0, first.1);
    app.runtime.secondary_up(first.0, first.1);
    app.settle();
    app.click("menu-paste-crop");
    app.wait_until("the paste on the selection", |state| {
        state.photos.crop_of(0).is_some()
    });
    assert!(app.state().crop_tool().is_none());
}

#[test]
fn paste_in_the_tool_leaves_the_frame_of_a_photo_shown_in_another_shape() {
    let folder = two_jpegs();
    let portrait = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:01", 6);
    std::fs::write(folder.path().join("b.jpg"), portrait).unwrap();
    let mut app = open_the_tool(&folder);
    draw_a_frame(&mut app);
    app.click("crop-copy");
    wait_for_the_copy(&mut app);
    app.press(Key::Escape);
    open_the_tool_on_the_next_photo(&mut app);
    let whole = cut_size(&app);

    app.click("crop-paste");

    assert_eq!(cut_size(&app), whole);
    assert!(app.shows_text("No crop pasted. Skipped 1: different shape"));
}
