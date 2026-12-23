use photorig_core::{ColorLabel, Rating};

use super::*;
use crate::panels::PanelEdge;
use crate::strip_geometry::StripMetrics;
use crate::theme::size;

const LAPTOP: (f32, f32) = (1280.0, 800.0);
const MIDDLE_OF_THE_FOLDER: usize = 100;

fn in_single_view_around_the_middle(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.move_cursor(MIDDLE_OF_THE_FOLDER, transaction);
        transaction.instant();
    });
    app.type_text("e");
    app.settle();
}

fn strip_length(app: &mut Harness, length: f32) {
    app.runtime.update(|state, transaction| {
        state.resize_panel(PanelEdge::Filmstrip, length);
        transaction.instant();
    });
    app.settle();
    app.settle();
    app.wait_for_the_strip_pictures();
}

fn frame_indices(app: &Harness) -> Vec<usize> {
    let mut indices: Vec<usize> = app
        .runtime
        .elements()
        .into_iter()
        .filter_map(|element| element.key?.strip_prefix('s')?.parse().ok())
        .collect();
    indices.sort_by(|first, second| {
        rect_of(app, &format!("s{first}"))[0].total_cmp(&rect_of(app, &format!("s{second}"))[0])
    });
    indices
}

fn frames_in_view(app: &Harness) -> Vec<usize> {
    let [strip_left, _, strip_width, _] = rect_of(app, "filmstrip");
    frame_indices(app)
        .into_iter()
        .filter(|index| {
            let [left, _, width, _] = rect_of(app, &format!("s{index}"));
            left >= strip_left - 0.5 && left + width <= strip_left + strip_width + 0.5
        })
        .collect()
}

fn frame_count(app: &Harness) -> usize {
    frames_in_view(app).len()
}

fn single_view_at(window: (f32, f32)) -> Harness {
    single_view_at_scale(window, 1.0)
}

fn single_view_at_scale(window: (f32, f32), scale: f32) -> Harness {
    let options = Options {
        synthetic_count: 300,
        ..Options::default()
    };
    let mut app = launch_in_a_window_at_scale(options, tempfile::tempdir().unwrap(), window, scale);
    in_single_view_around_the_middle(&mut app);
    app.wait_for_the_strip_pictures();
    app
}

fn mark_everything(app: &mut Harness, rating: u8) {
    app.runtime.update(|state, transaction| {
        for index in 0..state.photos.image_count() {
            let label = Some(ColorLabel::Red);
            state
                .photos
                .stage_marks(index, Rating::new(rating).unwrap(), label, true);
            state.photos.stage_voice_memo(index, "memo.m4a".into());
        }
        transaction.instant();
    });
    app.settle();
}

fn wait_for_thumbnails_of_the_frames(app: &mut Harness) {
    let shown = frame_indices(app);
    app.wait_until("the thumbnails of the frames", |state| {
        shown
            .iter()
            .all(|&index| state.thumbnails.decoded(index).is_some())
    });
    app.runtime.update(|_, transaction| transaction.instant());
    app.settle();
    app.settle();
}

fn text_of(app: &Harness, key: &str) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
}

#[test]
fn the_default_filmstrip_shows_at_least_twice_as_many_frames_as_before() {
    let mut app = single_view_at(SIZE);
    let denser = frame_count(&app);
    strip_length(&mut app, size::STRIP_BEFORE_DENSER);
    let before = frame_count(&app);

    assert!(denser >= 2 * before, "{denser} frames now, {before} before");
}

#[test]
fn the_default_frames_are_44_points_tall() {
    let app = single_view_at(SIZE);

    assert_eq!(rect_of(&app, "strip-picture100")[3], 44.0);
}

#[test]
fn the_smallest_strip_shows_at_least_15_frames_on_a_laptop() {
    for window in [SIZE, LAPTOP] {
        let mut app = single_view_at(window);

        strip_length(&mut app, *size::STRIP_LENGTHS.start());

        assert_eq!(rect_of(&app, "strip-picture100")[3], 28.0);
        assert!(frame_count(&app) >= 15, "{window:?}: {}", frame_count(&app));
    }
}

#[test]
fn the_frames_in_view_fill_the_width_of_the_strip_and_include_the_current_photo() {
    for length in [*size::STRIP_LENGTHS.start(), size::STRIP, 150.0] {
        let mut app = single_view_at(SIZE);
        strip_length(&mut app, length);
        let [strip_left, _, strip_width, _] = rect_of(&app, "filmstrip");
        let metrics = StripMetrics::for_length(length);

        let in_view = frames_in_view(&app);
        let first = rect_of(&app, &format!("s{}", in_view[0]));
        let last = rect_of(&app, &format!("s{}", in_view[in_view.len() - 1]));
        let current = rect_of(&app, &format!("s{}", app.state().browsing.cursor()));

        let widest_frame_and_gap = 2.0 * metrics.frame_height + metrics.frame_gap;
        assert!(first[0] <= strip_left + widest_frame_and_gap, "{length}");
        assert!(
            last[0] + last[2] >= strip_left + strip_width - widest_frame_and_gap,
            "{length}"
        );
        assert!(in_view.contains(&app.state().browsing.cursor()), "{length}");
        assert!(
            current[0] >= strip_left && current[0] + current[2] <= strip_left + strip_width,
            "{length}: the current frame is cut off by the strip"
        );
    }
}

#[test]
fn dragging_the_top_edge_resizes_the_strip_between_the_new_limits_and_remembers_it() {
    let mut app = single_view_at(SIZE);
    let (_, y) = app.position("resize-filmstrip");
    let drag = |app: &mut Harness, dy: f32| {
        let (x, y) = app.position("resize-filmstrip");
        app.runtime.pointer_move(x, y);
        app.runtime.pointer_down(x, y);
        app.runtime.pointer_move(x, y + dy / 2.0);
        app.runtime.pointer_move(x, y + dy);
        app.runtime.pointer_up(x, y + dy);
        app.settle();
        app.settle();
    };
    assert!(y > 0.0);

    drag(&mut app, 1_000.0);
    assert_eq!(rect_of(&app, "filmstrip")[3], *size::STRIP_LENGTHS.start());
    assert_eq!(rect_of(&app, "strip-picture100")[3], 28.0);

    drag(&mut app, -2_000.0);
    assert_eq!(rect_of(&app, "filmstrip")[3], *size::STRIP_LENGTHS.end());
    assert_eq!(rect_of(&app, "strip-picture100")[3], 282.0);

    drag(&mut app, 1_000.0);
    drag(&mut app, -21.0);
    let saved_height = app.saved_state().panels.length_of(PanelEdge::Filmstrip);
    assert_eq!(saved_height, 70.0);
}

#[test]
fn a_saved_filmstrip_height_inside_the_new_range_keeps_working() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("settings.toml"),
        "[panels]\nfilmstrip_height = 150.0\n",
    )
    .unwrap();

    let mut app = synthetic_with_config(300, config);
    in_single_view_around_the_middle(&mut app);

    assert_eq!(rect_of(&app, "filmstrip")[3], 150.0);
}

#[test]
fn a_filmstrip_left_at_the_old_default_moves_to_the_new_default() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("settings.toml"),
        "[panels]\nfilmstrip_height = 122.0\n",
    )
    .unwrap();

    let mut app = synthetic_with_config(300, config);
    in_single_view_around_the_middle(&mut app);

    assert_eq!(rect_of(&app, "filmstrip")[3], size::STRIP);
}

#[test]
fn a_saved_filmstrip_height_outside_the_new_range_is_clamped() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("settings.toml"),
        "[panels]\nfilmstrip_height = 900.0\n",
    )
    .unwrap();

    let mut app = synthetic_with_config(300, config);
    in_single_view_around_the_middle(&mut app);

    assert_eq!(rect_of(&app, "filmstrip")[3], *size::STRIP_LENGTHS.end());
}

#[test]
fn the_stars_become_one_compact_text_below_36_point_frames_and_stay_spelled_above() {
    let mut app = single_view_at(SIZE);
    mark_everything(&mut app, 3);

    strip_length(&mut app, *size::STRIP_LENGTHS.start());
    assert_eq!(text_of(&app, "strip-stars100").as_deref(), Some("3★"));
    strip_length(&mut app, size::STRIP);

    assert_eq!(text_of(&app, "strip-stars100").as_deref(), Some("★★★"));
}

#[test]
fn marks_never_leave_their_frame_into_the_neighbour_at_any_strip_size() {
    let mut app = single_view_at(SIZE);
    mark_everything(&mut app, 5);
    for length in [
        *size::STRIP_LENGTHS.start(),
        52.0,
        56.0,
        60.0,
        size::STRIP,
        90.0,
        size::STRIP_BEFORE_DENSER,
        200.0,
    ] {
        strip_length(&mut app, length);
        wait_for_thumbnails_of_the_frames(&mut app);
        let frames = frame_indices(&app);
        let portrait_frames = frames
            .iter()
            .filter(|&&index| {
                rect_of(&app, &format!("strip-picture{index}"))[2]
                    < 0.7 * rect_of(&app, &format!("strip-picture{index}"))[3]
            })
            .count();
        assert!(portrait_frames > 0, "{length}: no portrait frame in view");

        for pair in frames.windows(2) {
            let next_left = rect_of(&app, &format!("s{}", pair[1]))[0];
            let [slot_left, _, slot_width, _] = rect_of(&app, &format!("s{}", pair[0]));
            for mark in ["strip-memo", "strip-stars", "strip-dot", "tag"] {
                let key = format!("{mark}{}", pair[0]);
                if !app.shows(&key) {
                    continue;
                }
                let [left, _, width, _] = rect_of(&app, &key);
                assert!(left >= slot_left - 0.5, "{length} {mark}{}", pair[0]);
                assert!(
                    left + width <= slot_left + slot_width + 0.5,
                    "{length} {mark}{}: {} past {}",
                    pair[0],
                    left + width,
                    slot_left + slot_width
                );
                assert!(left + width <= next_left, "{length} {mark}{}", pair[0]);
            }
        }
    }
}

#[test]
fn no_strip_mark_extends_past_its_slot_at_scale_1_or_2() {
    for scale in [1.0, 2.0] {
        let mut app = single_view_at_scale(SIZE, scale);
        mark_everything(&mut app, 5);
        for length in [
            *size::STRIP_LENGTHS.start(),
            52.0,
            56.0,
            58.0,
            60.0,
            62.0,
            size::STRIP,
            90.0,
            size::STRIP_BEFORE_DENSER,
            200.0,
        ] {
            strip_length(&mut app, length);
            wait_for_thumbnails_of_the_frames(&mut app);

            for index in frame_indices(&app) {
                let [slot_left, _, slot_width, _] = rect_of(&app, &format!("s{index}"));
                for mark in ["strip-memo", "strip-stars", "strip-dot", "tag"] {
                    let key = format!("{mark}{index}");
                    if !app.shows(&key) {
                        continue;
                    }
                    let [left, _, width, _] = rect_of(&app, &key);
                    assert!(
                        left >= slot_left && left + width <= slot_left + slot_width,
                        "scale {scale}, length {length}, {key}: {left}..{} outside {slot_left}..{}",
                        left + width,
                        slot_left + slot_width
                    );
                }
            }
        }
    }
}

#[test]
fn marks_keep_apart_from_each_other_under_the_narrowest_portrait_frame() {
    let mut app = single_view_at(SIZE);
    mark_everything(&mut app, 5);
    strip_length(&mut app, *size::STRIP_LENGTHS.start());
    wait_for_thumbnails_of_the_frames(&mut app);
    let portrait = frame_indices(&app)
        .into_iter()
        .find(|&index| {
            let [_, _, width, height] = rect_of(&app, &format!("strip-picture{index}"));
            width < 0.7 * height
        })
        .expect("a portrait frame in view");

    let stars = rect_of(&app, &format!("strip-stars{portrait}"));
    let dot = rect_of(&app, &format!("strip-dot{portrait}"));
    let tag = rect_of(&app, &format!("tag{portrait}"));

    assert!(stars[0] + stars[2] <= dot[0]);
    assert!(dot[0] + dot[2] <= tag[0]);
    assert!(dot[1] >= stars[1] - 1.0 && dot[1] + dot[3] <= stars[1] + stars[3] + 3.0);
}

#[test]
fn the_gap_between_frames_scales_with_the_strip() {
    let mut app = single_view_at(SIZE);
    let gap = |app: &Harness| {
        let frames = frame_indices(app);
        let first = rect_of(app, &format!("s{}", frames[0]));
        let second = rect_of(app, &format!("s{}", frames[1]));
        second[0] - (first[0] + first[2])
    };

    strip_length(&mut app, *size::STRIP_LENGTHS.start());
    let smallest = gap(&app);
    strip_length(&mut app, size::STRIP);
    let default = gap(&app);
    strip_length(&mut app, size::STRIP_BEFORE_DENSER);
    let roomy = gap(&app);

    assert_eq!((smallest, roomy), (5.0, 10.0));
    assert!(smallest < default && default < roomy);
}

#[test]
fn the_frames_keep_the_strip_free_of_overflow_at_every_size() {
    let mut app = single_view_at(SIZE);
    for length in *size::STRIP_LENGTHS.start() as u32..=*size::STRIP_LENGTHS.end() as u32 {
        if length % 7 != 0 {
            continue;
        }
        strip_length(&mut app, length as f32);
        let strip = rect_of(&app, "filmstrip");
        for index in frame_indices(&app) {
            let [_, top, _, height] = rect_of(&app, &format!("s{index}"));
            assert!(
                top >= strip[1] - 0.5,
                "{length}: frame {index} above the strip"
            );
            assert!(
                top + height <= strip[1] + strip[3] + 0.5,
                "{length}: frame {index} below the strip"
            );
            let [_, picture_top, _, picture_height] =
                rect_of(&app, &format!("strip-picture{index}"));
            let outline_room =
                size::OUTLINE + StripMetrics::for_length(length as f32).outline_offset;
            assert!(
                picture_top - outline_room >= strip[1] - 0.5
                    && picture_top + picture_height + outline_room <= strip[1] + strip[3] + 0.5,
                "{length}: the outline of frame {index} leaves the strip"
            );
        }
    }
}

#[test]
fn the_memo_mark_is_the_first_to_go_under_a_narrow_frame_and_stays_under_wide_ones() {
    let mut app = single_view_at(SIZE);
    mark_everything(&mut app, 5);
    strip_length(&mut app, *size::STRIP_LENGTHS.start());
    wait_for_thumbnails_of_the_frames(&mut app);

    for index in frame_indices(&app) {
        let [_, _, width, height] = rect_of(&app, &format!("strip-picture{index}"));
        let narrow = width < 0.7 * height;
        assert_eq!(app.shows(&format!("strip-memo{index}")), !narrow, "{index}");
        assert!(app.shows(&format!("tag{index}")), "{index}");
        assert!(app.shows(&format!("strip-stars{index}")), "{index}");
        assert!(app.shows(&format!("strip-dot{index}")), "{index}");
    }
}
