use std::sync::LazyLock;

use photorig_preview::{FocusArea, FocusPoints, RgbaImage, encode_jpeg};
use rune::{Cursor, GesturePhase, Key, MagnifyEvent, WheelEvent};
use tempfile::TempDir;

use super::memory::{DecodingTurn, wait_for_a_decoding_turn};
use super::*;
use crate::state::ViewMode;

pub(super) const LONG_EDGE: u32 = 3000;
const SHORT_EDGE: u32 = 2000;
const ASPECT: f32 = LONG_EDGE as f32 / SHORT_EDGE as f32;
const PORTRAIT_PHOTO: usize = 3;
const PHOTOS: usize = 6;
const ONE_NOTCH_IN: f32 = 1.0;
const SCREEN_WIDTH: u32 = 2560;
const WIDER_THAN_THE_LARGEST_TEXTURE: u32 = 8256;

static LANDSCAPE_JPEG: LazyLock<Vec<u8>> = LazyLock::new(|| grey_jpeg(LONG_EDGE, SHORT_EDGE));
static PORTRAIT_JPEG: LazyLock<Vec<u8>> = LazyLock::new(|| grey_jpeg(SHORT_EDGE, LONG_EDGE));

pub(super) struct SingleView {
    app: Harness,
    _folder: TempDir,
    _turn: DecodingTurn,
}

impl std::ops::Deref for SingleView {
    type Target = Harness;

    fn deref(&self) -> &Harness {
        &self.app
    }
}

impl std::ops::DerefMut for SingleView {
    fn deref_mut(&mut self) -> &mut Harness {
        &mut self.app
    }
}

pub(super) fn grey_jpeg(width: u32, height: u32) -> Vec<u8> {
    let grey = RgbaImage {
        width,
        height,
        pixels: [90, 90, 90, 255].repeat((width * height) as usize),
    };
    encode_jpeg(&grey, 60).unwrap()
}

fn photos_of_known_size() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..PHOTOS {
        let jpeg: &[u8] = match number == PORTRAIT_PHOTO {
            true => &PORTRAIT_JPEG,
            false => &LANDSCAPE_JPEG,
        };
        std::fs::write(folder.path().join(format!("photo{number}.jpg")), jpeg).unwrap();
    }
    folder
}

fn single_view_of_decoded_photos() -> SingleView {
    single_view_with_keymap(None)
}

fn single_view_with_keymap(keymap: Option<PathBuf>) -> SingleView {
    let turn = wait_for_a_decoding_turn();
    single_view_once_decoded(photos_of_known_size(), keymap, turn)
}

pub(super) fn single_view_of_a_decoded_photo_over_four_times_the_stage() -> SingleView {
    let turn = wait_for_a_decoding_turn();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("large.jpg"), grey_jpeg(4800, 3200)).unwrap();
    single_view_once_decoded(folder, None, turn)
}

fn single_view_once_decoded(
    folder: TempDir,
    keymap: Option<PathBuf>,
    turn: DecodingTurn,
) -> SingleView {
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        keymap,
        ..Options::default()
    });
    app.type_text("e");
    app.wait_for_the_shown_picture();
    SingleView {
        app,
        _folder: folder,
        _turn: turn,
    }
}

fn zoom_level(app: &Harness) -> Option<f32> {
    app.state().browsing.zoomed_level()
}

fn stage_middle(app: &Harness) -> (f32, f32) {
    let [left, top, width, height] = rect_of(app, "stage");
    (left + width / 2.0, top + height / 2.0)
}

fn off_middle(app: &Harness) -> (f32, f32) {
    let (x, y) = stage_middle(app);
    (x + 90.0, y - 60.0)
}

fn zoomed_rect(app: &Harness) -> [f32; 4] {
    rect_of(app, "zoomed-picture")
}

fn fitted_picture_rect(app: &Harness) -> [f32; 4] {
    let [left, top, width, height] = rect_of(app, "fitted");
    let (picture_width, picture_height) = match width / height > ASPECT {
        true => (height * ASPECT, height),
        false => (width, width / ASPECT),
    };
    [
        left + (width - picture_width) / 2.0,
        top + (height - picture_height) / 2.0,
        picture_width,
        picture_height,
    ]
}

pub(super) fn fraction_at([left, top, width, height]: [f32; 4], (x, y): (f32, f32)) -> (f32, f32) {
    ((x - left) / width, (y - top) / height)
}

pub(super) fn point_of(
    [left, top, width, height]: [f32; 4],
    (across, down): (f32, f32),
) -> (f32, f32) {
    (left + across * width, top + down * height)
}

pub(super) fn assert_within_a_pixel((x, y): (f32, f32), (wanted_x, wanted_y): (f32, f32)) {
    assert!(
        (x - wanted_x).abs() <= 1.0 && (y - wanted_y).abs() <= 1.0,
        "({x}, {y}) is not at ({wanted_x}, {wanted_y})"
    );
}

fn ctrl_wheel(app: &mut Harness, (x, y): (f32, f32), ticks: f32) {
    let delta = 1.2_f32.powf(ticks) - 1.0;
    app.runtime.magnify_event(
        MagnifyEvent::new(delta)
            .at(x, y)
            .wheel(true)
            .ticks(Some(ticks)),
    );
    app.settle();
}

fn pinch(app: &mut Harness, (x, y): (f32, f32), delta: f32) {
    for (phase, delta) in [
        (GesturePhase::Began, 0.0),
        (GesturePhase::Moved, delta),
        (GesturePhase::Ended, 0.0),
    ] {
        app.runtime
            .magnify_event(MagnifyEvent::new(delta).at(x, y).phase(phase));
        app.settle();
    }
}

fn notch(app: &mut Harness, dy: f32) {
    let (x, y) = stage_middle(app);
    app.runtime
        .wheel_event(WheelEvent::new(0.0, dy).at(x, y).notch(true));
    app.settle();
    app.runtime.wheel_ended();
}

fn trackpad_scroll(app: &mut Harness, dx: f32, dy: f32) {
    let (x, y) = stage_middle(app);
    app.runtime
        .wheel_event(WheelEvent::new(dx, dy).at(x, y).precise(true));
    app.settle();
    app.runtime.wheel_ended();
    let_the_wheel_run_die_down(app);
}

pub(super) fn let_the_wheel_run_die_down(app: &mut Harness) {
    for _ in 0..60 {
        app.runtime.frame(1.0 / 60.0);
    }
}

fn space() -> KeyEvent {
    KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    }
}

fn drag_the_stage(app: &mut Harness, (dx, dy): (f32, f32)) {
    let (x, y) = stage_middle(app);
    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.settle();
    app.runtime.pointer_move(x + dx / 2.0, y + dy / 2.0);
    app.settle();
    app.runtime.pointer_move(x + dx, y + dy);
    app.settle();
    app.runtime.pointer_up(x + dx, y + dy);
    app.settle();
}

pub(super) fn moved_by(before: [f32; 4], after: [f32; 4]) -> (f32, f32) {
    (after[0] - before[0], after[1] - before[1])
}

#[test]
fn ctrl_wheel_from_fit_zooms_in_around_the_pointed_spot() {
    let mut app = single_view_of_decoded_photos();
    let pointer = off_middle(&app);
    let fitted = fitted_picture_rect(&app);
    let pointed = fraction_at(fitted, pointer);

    ctrl_wheel(&mut app, pointer, 9.0);

    assert!(zoom_level(&app).is_some());
    assert!(zoomed_rect(&app)[2] > fitted[2] * 4.9);
    assert_within_a_pixel(point_of(zoomed_rect(&app), pointed), pointer);
}

#[test]
fn ctrl_wheel_and_pinch_keep_the_pointed_spot_while_zoomed() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("z");
    let pointer = off_middle(&app);
    let pointed = fraction_at(zoomed_rect(&app), pointer);

    ctrl_wheel(&mut app, pointer, ONE_NOTCH_IN);
    assert_within_a_pixel(point_of(zoomed_rect(&app), pointed), pointer);
    pinch(&mut app, pointer, 0.35);
    assert_within_a_pixel(point_of(zoomed_rect(&app), pointed), pointer);
    pinch(&mut app, pointer, -0.5);

    assert_within_a_pixel(point_of(zoomed_rect(&app), pointed), pointer);
    assert!((zoom_level(&app).unwrap() - 0.81).abs() < 0.001);
}

#[test]
fn command_wheel_zooms_too_where_it_arrives_as_a_wheel() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("z");
    let (x, y) = off_middle(&app);
    let pointed = fraction_at(zoomed_rect(&app), (x, y));

    app.runtime.wheel_event(
        WheelEvent::new(0.0, 120.0)
            .at(x, y)
            .notch(true)
            .mods(command()),
    );
    app.settle();

    assert_eq!(app.state().browsing.cursor(), 0);
    assert!((zoom_level(&app).unwrap() - 1.2).abs() < 0.001);
    assert_within_a_pixel(point_of(zoomed_rect(&app), pointed), (x, y));
}

#[test]
fn continuous_zoom_stops_at_four_hundred_percent() {
    let mut app = single_view_of_decoded_photos();
    let pointer = off_middle(&app);

    for _ in 0..40 {
        ctrl_wheel(&mut app, pointer, ONE_NOTCH_IN);
    }

    assert_eq!(zoom_level(&app), Some(4.0));
    assert!(app.shows_text("400 %"));
}

#[test]
fn zooming_out_past_fit_returns_to_fit() {
    let mut app = single_view_of_decoded_photos();
    let pointer = off_middle(&app);
    ctrl_wheel(&mut app, pointer, 6.0);

    pinch(&mut app, pointer, -0.9);

    assert_eq!(zoom_level(&app), None);
    assert!(app.shows("fitted") && !app.shows("zoomed-picture"));
    assert!(!app.shows("zoom-level"));
    pinch(&mut app, pointer, -0.5);
    assert_eq!(zoom_level(&app), None);
}

#[test]
fn zoom_keys_step_through_the_levels_with_and_without_command() {
    let mut app = single_view_of_decoded_photos();

    app.command_key('=');
    assert_eq!(zoom_level(&app), Some(1.0 / 3.0));
    app.type_text("+");
    assert_eq!(zoom_level(&app), Some(0.5));
    app.command_key('+');
    assert_eq!(zoom_level(&app), Some(2.0 / 3.0));
    app.type_text("-");
    assert_eq!(zoom_level(&app), Some(0.5));
    app.command_key('-');
    assert_eq!(zoom_level(&app), Some(1.0 / 3.0));
    app.command_key('-');

    assert_eq!(zoom_level(&app), None);
}

#[test]
fn a_key_step_keeps_the_middle_of_the_view_where_it_was() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("z");
    trackpad_scroll(&mut app, 400.0, -250.0);
    let middle = stage_middle(&app);
    let looked_at = fraction_at(zoomed_rect(&app), middle);

    app.type_text("+");

    assert_eq!(zoom_level(&app), Some(2.0));
    assert_within_a_pixel(point_of(zoomed_rect(&app), looked_at), middle);
}

#[test]
fn zooming_in_from_fit_by_key_opens_on_the_focus_point() {
    let mut app = single_view_of_decoded_photos();
    app.runtime.update(|state, _| {
        let photo = state.photos.records()[0].id;
        let focus = FocusPoints {
            primary: Some(FocusArea {
                center_x: 0.3,
                center_y: 0.7,
                width: 0.05,
                height: 0.05,
            }),
            others: Vec::new(),
        };
        state.photos.stage_shooting_info(photo).focus = focus;
    });

    app.type_text("z");

    let middle = stage_middle(&app);
    assert_within_a_pixel(point_of(zoomed_rect(&app), (0.3, 0.7)), middle);
}

#[test]
fn fit_and_actual_size_are_bindable_actions() {
    let keymap = tempfile::tempdir().unwrap();
    let path = keymap.path().join("keymap.toml");
    std::fs::write(
        &path,
        "[actions]\nzoom_fit = [\"f\"]\nzoom_actual_size = [\"a\"]\n",
    )
    .unwrap();
    let mut app = single_view_with_keymap(Some(path));

    app.type_text("a");
    app.type_text("+");
    app.type_text("a");
    assert_eq!(zoom_level(&app), Some(1.0));
    app.type_text("f");

    assert_eq!(zoom_level(&app), None);
}

#[test]
fn a_notched_wheel_changes_photo_at_fit_and_when_zoomed() {
    let mut app = single_view_of_decoded_photos();

    notch(&mut app, -120.0);
    assert_eq!(app.state().browsing.cursor(), 1);
    app.type_text("z");
    notch(&mut app, -120.0);
    assert_eq!(app.state().browsing.cursor(), 2);
    notch(&mut app, 120.0);

    assert_eq!(app.state().browsing.cursor(), 1);
    assert_eq!(zoom_level(&app), Some(1.0));
}

#[test]
fn the_next_photo_keeps_the_zoom_and_the_spot_in_the_frame_even_past_a_portrait() {
    let mut app = single_view_of_decoded_photos();
    notch(&mut app, -120.0);
    notch(&mut app, -120.0);
    app.wait_for_the_shown_picture();
    app.type_text("z");
    app.type_text("+");
    trackpad_scroll(&mut app, 1500.0, -900.0);
    let middle = stage_middle(&app);
    let looked_at = fraction_at(zoomed_rect(&app), middle);

    notch(&mut app, -120.0);
    app.wait_for_the_shown_picture();
    let portrait = zoomed_rect(&app);
    assert!(portrait[3] > portrait[2]);
    assert_within_a_pixel(point_of(portrait, looked_at), middle);
    notch(&mut app, -120.0);
    app.wait_for_the_shown_picture();

    assert_eq!(app.state().browsing.cursor(), 4);
    assert_eq!(zoom_level(&app), Some(2.0));
    assert_within_a_pixel(point_of(zoomed_rect(&app), looked_at), middle);
}

#[test]
fn a_trackpad_pans_a_zoomed_photo_on_both_axes_and_keeps_coasting() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("z");
    let before = zoomed_rect(&app);

    trackpad_scroll(&mut app, -140.0, 90.0);
    assert_within_a_pixel(moved_by(before, zoomed_rect(&app)), (-140.0, 90.0));
    let (x, y) = stage_middle(&app);
    app.runtime.wheel_event(
        WheelEvent::new(-60.0, 0.0)
            .at(x, y)
            .precise(true)
            .momentum(true),
    );
    app.settle();

    assert_within_a_pixel(moved_by(before, zoomed_rect(&app)), (-200.0, 90.0));
    assert_eq!(app.state().browsing.cursor(), 0);
}

#[test]
fn a_trackpad_moves_through_the_photos_at_fit() {
    let mut app = single_view_of_decoded_photos();

    trackpad_scroll(&mut app, 0.0, -100.0);

    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn dragging_pans_a_zoomed_photo_with_or_without_space_held() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("z");
    let start = zoomed_rect(&app);

    drag_the_stage(&mut app, (120.0, -70.0));
    let dragged = zoomed_rect(&app);
    assert_within_a_pixel(moved_by(start, dragged), (120.0, -70.0));
    app.runtime.key(space());
    drag_the_stage(&mut app, (-50.0, 30.0));
    app.runtime.key_up(space());
    app.settle();

    assert_within_a_pixel(moved_by(dragged, zoomed_rect(&app)), (-50.0, 30.0));
    assert_eq!(zoom_level(&app), Some(1.0));
}

#[test]
fn zooming_in_the_middle_of_a_drag_is_not_undone_by_the_rest_of_it() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("z");
    let (x, y) = stage_middle(&app);
    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.runtime.pointer_move(x + 40.0, y);
    app.settle();
    ctrl_wheel(&mut app, (x + 40.0, y), ONE_NOTCH_IN);
    let zoomed = zoomed_rect(&app);

    app.runtime.pointer_move(x + 70.0, y);
    app.settle();

    assert_within_a_pixel(moved_by(zoomed, zoomed_rect(&app)), (30.0, 0.0));
}

#[test]
fn a_zoomed_photo_shows_an_open_hand_that_closes_while_dragged() {
    let mut app = single_view_of_decoded_photos();
    let (x, y) = stage_middle(&app);
    app.runtime.pointer_move(x, y);
    app.settle();
    assert_eq!(app.runtime.cursor(), Cursor::Default);
    app.type_text("z");
    app.runtime.pointer_move(x + 1.0, y);
    app.settle();
    assert_eq!(app.runtime.cursor(), Cursor::Grab);

    app.runtime.pointer_down(x + 1.0, y);
    app.runtime.pointer_move(x + 30.0, y);
    app.settle();
    assert_eq!(app.runtime.cursor(), Cursor::Grabbing);
    app.runtime.pointer_up(x + 30.0, y);
    app.settle();

    assert_eq!(app.runtime.cursor(), Cursor::Grab);
}

fn pixels_drawn_across_the_photo(app: &Harness) -> f32 {
    let zoomed = app.state().zoomed_picture(1.0).unwrap();
    match zoomed.detail {
        Some(detail) => detail.texture.size().0 as f32 / detail.shown.width(),
        None => zoomed.texture.size().0 as f32,
    }
}

fn assert_draws_every_pixel_across(app: &Harness, width: u32) {
    let drawn = pixels_drawn_across_the_photo(app);
    assert!((drawn - width as f32).abs() < 1.0, "{drawn} of {width}");
}

#[test]
fn zooming_past_the_screen_preview_draws_the_full_picture() {
    let mut app = single_view_of_decoded_photos();

    app.type_text("+");
    app.wait_for_the_shown_picture();
    assert_draws_every_pixel_across(&app, SCREEN_WIDTH);
    app.type_text("z");
    app.type_text("z");
    app.wait_for_the_shown_picture();

    assert_draws_every_pixel_across(&app, LONG_EDGE);
}

#[test]
fn a_photo_wider_than_the_largest_texture_draws_its_own_pixels_at_actual_size() {
    let turn = wait_for_a_decoding_turn();
    let folder = tempfile::tempdir().unwrap();
    let wide = grey_jpeg(WIDER_THAN_THE_LARGEST_TEXTURE, SHORT_EDGE);
    std::fs::write(folder.path().join("wide.jpg"), wide).unwrap();
    let mut app = single_view_once_decoded(folder, None, turn);

    app.type_text("z");
    app.wait_for_the_shown_picture();

    let detail = app.state().zoomed_picture(1.0).unwrap().detail.unwrap();
    assert_draws_every_pixel_across(&app, WIDER_THAN_THE_LARGEST_TEXTURE);
    assert!(app.runtime.images.has_slot(&detail.texture, 0));
}

pub(super) fn drag_outs_started(app: &Harness) -> Vec<String> {
    app.runtime
        .events
        .iter()
        .filter(|event| event.starts_with("drag-out "))
        .cloned()
        .collect()
}

#[test]
fn dragging_a_zoomed_photo_pans_it_instead_of_dragging_it_out() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("z");
    let start = zoomed_rect(&app);

    drag_the_stage(&mut app, (120.0, -70.0));

    assert_within_a_pixel(moved_by(start, zoomed_rect(&app)), (120.0, -70.0));
    assert!(drag_outs_started(&app).is_empty());
}

#[test]
fn dragging_a_photo_that_is_not_zoomed_drags_it_out() {
    let mut app = single_view_of_decoded_photos();

    drag_the_stage(&mut app, (120.0, -70.0));

    assert_eq!(drag_outs_started(&app).len(), 1);
    assert_eq!(zoom_level(&app), None);
}

#[test]
fn dragging_the_empty_margin_around_a_photo_that_is_not_zoomed_drags_nothing() {
    let mut app = single_view_of_decoded_photos();
    let [left, top, _, _] = rect_of(&app, "stage");

    app.runtime.pointer_move(left + 2.0, top + 2.0);
    app.runtime.pointer_down(left + 2.0, top + 2.0);
    app.settle();
    app.runtime.pointer_move(left + 60.0, top + 50.0);
    app.settle();
    app.runtime.pointer_up(left + 60.0, top + 50.0);
    app.settle();

    assert!(drag_outs_started(&app).is_empty());
}

pub(super) fn double_click(app: &mut Harness, pointer: (f32, f32)) {
    app.click_at(pointer);
    app.click_at(pointer);
}

#[test]
fn a_double_click_at_fit_zooms_to_actual_size_around_the_clicked_spot() {
    let mut app = single_view_of_decoded_photos();
    let pointer = off_middle(&app);
    let pointed = fraction_at(fitted_picture_rect(&app), pointer);

    double_click(&mut app, pointer);

    assert_eq!(zoom_level(&app), Some(1.0));
    assert_within_a_pixel(point_of(zoomed_rect(&app), pointed), pointer);
}

#[test]
fn a_double_click_when_zoomed_at_any_level_returns_to_fit() {
    for zoom_in in ["z", "+", "z+"] {
        let mut app = single_view_of_decoded_photos();
        for key in zoom_in.chars() {
            app.type_text(&key.to_string());
        }
        assert!(zoom_level(&app).is_some());
        let pointer = off_middle(&app);

        double_click(&mut app, pointer);

        assert_eq!(zoom_level(&app), None, "zoomed with {zoom_in:?}");
        assert!(app.shows("fitted") && !app.shows("zoomed-picture"));
    }
}

#[test]
fn a_double_tap_zooms_in_around_the_pointer_and_back_out_to_fit() {
    let mut app = single_view_of_decoded_photos();
    let (x, y) = off_middle(&app);
    let pointed = fraction_at(fitted_picture_rect(&app), (x, y));
    app.runtime.pointer_move(x, y);

    app.runtime.smart_magnify(x, y);
    app.settle();
    assert_eq!(zoom_level(&app), Some(1.0));
    assert_within_a_pixel(point_of(zoomed_rect(&app), pointed), (x, y));
    app.runtime.smart_magnify(x, y);
    app.settle();

    assert_eq!(zoom_level(&app), None);
}

#[test]
fn a_double_click_starts_neither_a_pan_nor_a_drag_out() {
    let mut app = single_view_of_decoded_photos();
    let (x, y) = off_middle(&app);

    double_click(&mut app, (x, y));
    let zoomed = zoomed_rect(&app);
    app.runtime.pointer_move(x + 40.0, y - 25.0);
    app.settle();

    assert_eq!(zoomed_rect(&app), zoomed);
    assert!(!app.state().browsing.zoom_is_grabbed());
    assert_eq!(app.runtime.cursor(), Cursor::Grab);
    double_click(&mut app, (x + 40.0, y - 25.0));
    assert_eq!(zoom_level(&app), None);
    assert!(drag_outs_started(&app).is_empty());
}

#[test]
fn a_single_click_leaves_the_zoom_alone() {
    let mut app = single_view_of_decoded_photos();
    let pointer = off_middle(&app);

    app.click_at(pointer);
    assert_eq!(zoom_level(&app), None);
    app.type_text("z");
    let zoomed = zoomed_rect(&app);
    let_the_double_click_interval_pass(&mut app);
    app.click_at(pointer);

    assert_eq!(zoom_level(&app), Some(1.0));
    assert_eq!(zoomed_rect(&app), zoomed);
}

pub(super) fn let_the_double_click_interval_pass(app: &mut Harness) {
    app.runtime.frame(1.0);
}

#[test]
fn a_double_click_in_compare_opens_single_view_without_zooming() {
    let mut app = single_view_of_decoded_photos();
    app.type_text("v");
    let pane = app.position("pane1");

    double_click(&mut app, pane);

    assert_eq!(app.state().browsing.cursor(), 1);
    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Single { zoomed: false }
    );
}

const SMALL_WINDOW: (f32, f32) = (1100.0, 700.0);
const LARGE_WINDOW: (f32, f32) = (2400.0, 1600.0);

fn a_large_photo_in_single_view(window: (f32, f32)) -> SingleView {
    let turn = wait_for_a_decoding_turn();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("large.jpg"), grey_jpeg(4800, 3200)).unwrap();
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), window);
    app.wait_until("the photo is listed", |state| {
        state.photos.image_count() == 1
    });
    app.type_text("e");
    app.wait_for_the_shown_picture();
    SingleView {
        app,
        _folder: folder,
        _turn: turn,
    }
}

pub(super) fn assert_sharp_wherever_it_shows(
    app: &Harness,
    viewport: &str,
    picture: &str,
    detail: &str,
) {
    let [left, top, width, height] = rect_of(app, viewport);
    let [picture_left, picture_top, picture_width, picture_height] = rect_of(app, picture);
    let [detail_left, detail_top, detail_width, detail_height] = rect_of(app, detail);
    let soft_strips = [
        detail_left - left.max(picture_left),
        detail_top - top.max(picture_top),
        (left + width).min(picture_left + picture_width) - (detail_left + detail_width),
        (top + height).min(picture_top + picture_height) - (detail_top + detail_height),
    ];
    assert!(
        soft_strips.iter().all(|&strip| strip <= 1.0),
        "soft strips {soft_strips:?} points wide at the left, top, right and bottom"
    );
}

fn assert_the_stage_is_sharp(app: &mut Harness) {
    app.wait_for_the_shown_picture();
    assert_sharp_wherever_it_shows(app, "stage", "zoomed-picture", "detail0");
}

fn detail_held(app: &Harness) -> Option<crate::detail_region::Region> {
    app.state().loupe.images[&0].detail
}

#[test]
fn a_zoomed_picture_stays_sharp_when_hiding_the_panels_or_resizing_grows_the_stage() {
    let mut app = a_large_photo_in_single_view(SMALL_WINDOW);
    app.type_text("z");
    assert_the_stage_is_sharp(&mut app);
    let held_at_first = detail_held(&app);

    app.runtime.set_viewport((1110.0, 705.0), 1.0);
    assert_the_stage_is_sharp(&mut app);
    assert_eq!(detail_held(&app), held_at_first);

    app.press(Key::Tab);
    assert_the_stage_is_sharp(&mut app);

    app.runtime.set_viewport(LARGE_WINDOW, 1.0);
    assert_the_stage_is_sharp(&mut app);
}

#[test]
fn a_zoomed_picture_stays_sharp_when_the_display_scale_changes() {
    let mut app = a_large_photo_in_single_view(SMALL_WINDOW);
    app.type_text("z");
    assert_the_stage_is_sharp(&mut app);

    app.runtime.set_viewport(SMALL_WINDOW, 3.0);

    assert_the_stage_is_sharp(&mut app);
}
