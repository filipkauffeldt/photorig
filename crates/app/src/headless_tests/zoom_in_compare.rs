use photorig_preview::{FocusArea, FocusPoints};
use rune::{Cursor, WheelEvent};
use tempfile::TempDir;

use super::memory::{DecodingTurn, wait_for_a_decoding_turn};
use super::zoom::{
    LONG_EDGE, assert_sharp_wherever_it_shows, assert_within_a_pixel, double_click,
    drag_outs_started, fraction_at, grey_jpeg, let_the_double_click_interval_pass,
    let_the_wheel_run_die_down, moved_by, point_of,
};
use super::*;
use crate::facts::tests::exif_tiff;
use crate::state::ViewMode;

const SHORT_EDGE: u32 = 2000;
const PHOTOS: usize = 5;

struct Compare {
    app: Harness,
    _folder: TempDir,
    _turn: DecodingTurn,
}

impl std::ops::Deref for Compare {
    type Target = Harness;

    fn deref(&self) -> &Harness {
        &self.app
    }
}

impl std::ops::DerefMut for Compare {
    fn deref_mut(&mut self) -> &mut Harness {
        &mut self.app
    }
}

fn grey_jpeg_taken(second: usize) -> Vec<u8> {
    let jpeg = grey_jpeg(LONG_EDGE, SHORT_EDGE);
    let tiff = exif_tiff("NIKON Z 6", &format!("2026:12:07 10:00:0{second}"), 1);
    let mut with_exif = jpeg[..2].to_vec();
    with_exif.extend([0xff, 0xe1]);
    with_exif.extend((tiff.len() as u16 + 8).to_be_bytes());
    with_exif.extend(b"Exif\0\0");
    with_exif.extend(tiff);
    with_exif.extend(&jpeg[2..]);
    with_exif
}

fn photos_of_one_size() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..PHOTOS {
        let jpeg = grey_jpeg_taken(number);
        std::fs::write(folder.path().join(format!("photo{number}.jpg")), jpeg).unwrap();
    }
    folder
}

fn compare_of_the_first(panes: usize) -> Compare {
    compare_with_keymap(panes, None)
}

fn compare_with_keymap(panes: usize, keymap: Option<PathBuf>) -> Compare {
    let turn = wait_for_a_decoding_turn();
    let folder = photos_of_one_size();
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        keymap,
        ..Options::default()
    });
    for _ in 1..panes {
        app.key_with(Key::Right, shift());
    }
    app.type_text("v");
    app.wait_until("every pane's preview", |state| {
        state.browsing.compare_panes().iter().all(|index| {
            state
                .loupe
                .images
                .get(index)
                .is_some_and(|image| image.textures.screen.size().0 > 0)
        })
    });
    Compare {
        app,
        _folder: folder,
        _turn: turn,
    }
}

fn wait_for_every_pane_detail(app: &mut Harness) {
    app.wait_until(
        "every pane's detail",
        State::every_pane_holds_the_detail_it_shows,
    );
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();
}

fn zoom_every_pane_to_actual_size(app: &mut Harness) {
    app.type_text("z");
    wait_for_every_pane_detail(app);
}

fn focus_at(app: &mut Harness, index: usize, (across, down): (f32, f32)) {
    app.runtime.update(move |state, _| {
        let photo = state.photos.records()[index].id;
        state.photos.stage_shooting_info(photo).focus = FocusPoints {
            primary: Some(FocusArea {
                center_x: across,
                center_y: down,
                width: 0.05,
                height: 0.05,
            }),
            others: Vec::new(),
        };
    });
}

fn zoom_level(app: &Harness) -> Option<f32> {
    app.state().browsing.zoomed_level()
}

fn pane_middle(app: &Harness, index: usize) -> (f32, f32) {
    let [left, top, width, height] = rect_of(app, &format!("pane-stage{index}"));
    (left + width / 2.0, top + height / 2.0)
}

fn zoomed_pane(app: &Harness, index: usize) -> [f32; 4] {
    rect_of(app, &format!("zoomed-pane{index}"))
}

fn zoomed_panes(app: &Harness) -> Vec<[f32; 4]> {
    app.state()
        .browsing
        .compare_panes()
        .iter()
        .map(|&index| zoomed_pane(app, index))
        .collect()
}

fn assert_every_pane_moved_by(app: &Harness, before: &[[f32; 4]], travel: (f32, f32)) {
    for (before, after) in before.iter().zip(zoomed_panes(app)) {
        assert_within_a_pixel(moved_by(*before, after), travel);
    }
}

fn drag_from(app: &mut Harness, (x, y): (f32, f32), (dx, dy): (f32, f32)) {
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

fn wheel_over(app: &mut Harness, (x, y): (f32, f32), wheel: WheelEvent) {
    app.runtime.wheel_event(wheel.at(x, y));
    app.settle();
    app.runtime.wheel_ended();
    let_the_wheel_run_die_down(app);
}

#[test]
fn z_zooms_every_pane_to_actual_size_each_around_its_own_focus_point() {
    let mut app = compare_of_the_first(3);
    focus_at(&mut app, 2, (0.3, 0.7));
    focus_at(&mut app, 0, (0.6, 0.4));

    zoom_every_pane_to_actual_size(&mut app);

    assert_eq!(app.state().browsing.cursor(), 2);
    assert_eq!(zoom_level(&app), Some(1.0));
    assert!(app.shows_text("100 %"));
    for (index, focus) in [(0, (0.6, 0.4)), (1, (0.3, 0.7)), (2, (0.3, 0.7))] {
        let zoomed = zoomed_pane(&app, index);
        assert_eq!(zoomed[2], LONG_EDGE as f32);
        assert_within_a_pixel(point_of(zoomed, focus), pane_middle(&app, index));
    }
}

fn detail_pixels(app: &Harness, index: usize) -> (u32, u32) {
    app.state().loupe.images[&index].textures.full.size()
}

fn rects_overlap_fully(outer: [f32; 4], inner: [f32; 4]) -> bool {
    let [left, top, width, height] = outer;
    let [inner_left, inner_top, inner_width, inner_height] = inner;
    left <= inner_left + 0.5
        && top <= inner_top + 0.5
        && left + width >= inner_left + inner_width - 0.5
        && top + height >= inner_top + inner_height - 0.5
}

#[test]
fn every_zoomed_pane_holds_only_the_part_it_shows_at_full_resolution() {
    let mut app = compare_of_the_first(4);

    zoom_every_pane_to_actual_size(&mut app);

    for index in 0..4 {
        let (width, height) = detail_pixels(&app, index);
        assert!(width * height > 0, "pane {index} holds no detail");
        assert!(
            u64::from(width) * u64::from(height) < u64::from(LONG_EDGE * SHORT_EDGE) / 2,
            "pane {index} holds {width} x {height}"
        );
        let pane = rect_of(&app, &format!("pane-stage{index}"));
        let detail = rect_of(&app, &format!("detail{index}"));
        assert!(
            rects_overlap_fully(detail, pane),
            "{detail:?} misses {pane:?}"
        );
    }
}

#[test]
fn panning_past_the_detail_brings_a_new_one_and_fit_lets_it_go() {
    let mut app = compare_of_the_first(2);
    zoom_every_pane_to_actual_size(&mut app);
    let first_detail = rect_of(&app, "detail0");
    let start = pane_middle(&app, 0);

    drag_from(&mut app, start, (-first_detail[2], -first_detail[3]));
    wait_for_every_pane_detail(&mut app);
    let pane = rect_of(&app, "pane-stage0");
    assert!(rects_overlap_fully(rect_of(&app, "detail0"), pane));
    app.type_text("z");

    assert_eq!(zoom_level(&app), None);
    for index in 0..2 {
        assert_eq!(detail_pixels(&app, index), (0, 0));
    }
}

#[test]
fn dragging_one_pane_pans_every_pane_alike() {
    let mut app = compare_of_the_first(2);
    zoom_every_pane_to_actual_size(&mut app);
    let before = zoomed_panes(&app);
    let start = pane_middle(&app, 0);
    app.runtime.pointer_move(start.0 + 1.0, start.1);
    app.settle();
    assert_eq!(app.runtime.cursor(), Cursor::Grab);

    drag_from(&mut app, start, (120.0, -70.0));

    assert_every_pane_moved_by(&app, &before, (120.0, -70.0));
    assert!(drag_outs_started(&app).is_empty());
    assert_eq!(zoom_level(&app), Some(1.0));
}

#[test]
fn a_trackpad_pans_every_zoomed_pane_and_a_mouse_wheel_does_not() {
    let mut app = compare_of_the_first(2);
    zoom_every_pane_to_actual_size(&mut app);
    let before = zoomed_panes(&app);
    let over_the_second_pane = pane_middle(&app, 1);

    wheel_over(
        &mut app,
        over_the_second_pane,
        WheelEvent::new(-140.0, 90.0).precise(true),
    );
    assert_every_pane_moved_by(&app, &before, (-140.0, 90.0));
    let panned = zoomed_panes(&app);
    wheel_over(
        &mut app,
        over_the_second_pane,
        WheelEvent::new(0.0, -120.0).notch(true),
    );

    assert_eq!(zoomed_panes(&app), panned);
    assert_eq!(zoom_level(&app), Some(1.0));
    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn zoom_steps_and_fit_apply_to_every_pane() {
    let keymap = tempfile::tempdir().unwrap();
    let path = keymap.path().join("keymap.toml");
    std::fs::write(&path, "[actions]\nzoom_fit = [\"f\"]\n").unwrap();
    let mut app = compare_with_keymap(2, Some(path));
    let every_pane_is_shown_at = |app: &Harness, level: f32| {
        zoomed_panes(app)
            .iter()
            .all(|zoomed| (zoomed[2] - LONG_EDGE as f32 * level).abs() < 1.0)
    };

    app.type_text("+");
    assert_eq!(zoom_level(&app), Some(0.25));
    assert!(every_pane_is_shown_at(&app, 0.25));
    app.type_text("+");
    assert_eq!(zoom_level(&app), Some(1.0 / 3.0));
    assert!(every_pane_is_shown_at(&app, 1.0 / 3.0));
    app.type_text("-");
    assert_eq!(zoom_level(&app), Some(0.25));
    assert!(every_pane_is_shown_at(&app, 0.25));
    app.type_text("f");

    assert_eq!(zoom_level(&app), None);
    assert!(!app.shows("zoomed-pane0") && !app.shows("zoomed-pane1"));
}

#[test]
fn a_key_step_keeps_the_middle_of_every_pane_where_it_was() {
    let mut app = compare_of_the_first(2);
    zoom_every_pane_to_actual_size(&mut app);
    let start = pane_middle(&app, 0);
    drag_from(&mut app, start, (300.0, -200.0));
    let looked_at: Vec<(f32, f32)> = [0, 1]
        .map(|index| fraction_at(zoomed_pane(&app, index), pane_middle(&app, index)))
        .into();

    app.type_text("+");

    assert_eq!(zoom_level(&app), Some(2.0));
    for (index, looked_at) in looked_at.into_iter().enumerate() {
        assert_within_a_pixel(
            point_of(zoomed_pane(&app, index), looked_at),
            pane_middle(&app, index),
        );
    }
}

#[test]
fn moving_the_active_pane_keeps_the_zoom_and_every_spot() {
    let mut app = compare_of_the_first(3);
    zoom_every_pane_to_actual_size(&mut app);
    let start = pane_middle(&app, 1);
    drag_from(&mut app, start, (60.0, -40.0));
    let panned = zoomed_panes(&app);

    app.press(Key::Left);
    assert_eq!(app.state().browsing.cursor(), 1);
    let_the_double_click_interval_pass(&mut app);
    let first_pane = pane_middle(&app, 0);
    app.click_at(first_pane);

    assert_eq!(app.state().browsing.cursor(), 0);
    assert_eq!(zoom_level(&app), Some(1.0));
    assert_eq!(zoomed_panes(&app), panned);
}

#[test]
fn leaving_compare_and_coming_back_starts_at_fit() {
    for leave in ["e", "g"] {
        let mut app = compare_of_the_first(2);
        zoom_every_pane_to_actual_size(&mut app);

        app.type_text(leave);
        assert_eq!(zoom_level(&app), None, "left with {leave:?}");
        app.type_text("v");

        assert_eq!(
            app.state().browsing.view_mode(),
            ViewMode::Compare { zoomed: false }
        );
        assert!(!app.shows("zoomed-pane0") && !app.shows("zoom-level"));
    }
}

#[test]
fn a_double_click_on_a_zoomed_pane_opens_single_view_at_fit() {
    let mut app = compare_of_the_first(2);
    zoom_every_pane_to_actual_size(&mut app);
    let_the_double_click_interval_pass(&mut app);

    let first_pane = pane_middle(&app, 0);
    double_click(&mut app, first_pane);

    assert_eq!(app.state().browsing.cursor(), 0);
    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Single { zoomed: false }
    );
}

#[test]
fn zoomed_panes_stay_sharp_when_the_window_grows() {
    let turn = wait_for_a_decoding_turn();
    let folder = tempfile::tempdir().unwrap();
    for name in ["left.jpg", "right.jpg"] {
        std::fs::write(folder.path().join(name), grey_jpeg(4800, 3200)).unwrap();
    }
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), (1100.0, 700.0));
    app.wait_until("both photos listed", |state| {
        state.photos.image_count() == 2
    });
    app.key_with(Key::Right, shift());
    app.type_text("v");
    zoom_every_pane_to_actual_size(&mut app);

    app.runtime.set_viewport((2400.0, 1600.0), 1.0);
    app.settle();
    wait_for_every_pane_detail(&mut app);

    for pane in 0..2 {
        assert_sharp_wherever_it_shows(
            &app,
            &format!("pane-stage{pane}"),
            &format!("zoomed-pane{pane}"),
            &format!("detail{pane}"),
        );
    }
    drop(turn);
}
