use std::sync::Arc;

use photorig_core::Action;
use photorig_preview::{RgbaImage, encode_jpeg};
use rune::{Key, PaintCommand};
use tempfile::TempDir;

use super::memory::{DecodingTurn, wait_for_a_decoding_turn};
use super::zoom::assert_within_a_pixel;
use super::*;
use crate::metadata::Field;

const LONG_EDGE: u32 = 3000;
const SHORT_EDGE: u32 = 2000;
const STRIPE: u32 = 100;
const EDGES: usize = (LONG_EDGE / STRIPE) as usize - 1;
const DARK: u32 = 60;
const LIGHT: u32 = 200;
const SHARP: usize = 0;
const SOFT: usize = 1;
// Full-size pixels: a mark is a block of two shown pixels, so it reaches that far from its edge.
const NEAR_AT_FIT: f32 = 3.5;
const NEAR_AT_ACTUAL_SIZE: f32 = 2.5;

struct Stripes {
    app: Harness,
    _folder: TempDir,
    _turn: DecodingTurn,
}

impl std::ops::Deref for Stripes {
    type Target = Harness;

    fn deref(&self) -> &Harness {
        &self.app
    }
}

impl std::ops::DerefMut for Stripes {
    fn deref_mut(&mut self) -> &mut Harness {
        &mut self.app
    }
}

pub(super) struct Drawn {
    order: usize,
    rect: [f32; 4],
    pub(super) transforms: Vec<[f32; 6]>,
    size: [u32; 2],
    rgba: Arc<[u8]>,
}

impl Drawn {
    fn marked_points(&self) -> Vec<(f32, f32)> {
        let [left, top, width, height] = self.rect;
        let [columns, rows] = self.size;
        (self.rgba.as_chunks::<4>().0.iter().enumerate())
            .filter(|(_, pixel)| pixel[3] > 0)
            .map(|(index, _)| {
                let (column, row) = (index as u32 % columns, index as u32 / columns);
                let point = (
                    left + (column as f32 + 0.5) / columns as f32 * width,
                    top + (row as f32 + 0.5) / rows as f32 * height,
                );
                self.transforms
                    .iter()
                    .rev()
                    .fold(point, |(x, y), [a, b, c, d, tx, ty]| {
                        (a * x + b * y + tx, c * x + d * y + ty)
                    })
            })
            .collect()
    }
}

fn striped_jpeg(is_sharp: bool) -> Vec<u8> {
    let brightness = |column: u32| {
        let is_light = (column / STRIPE) % 2 == 1;
        let into_stripe = column % STRIPE;
        let value = match (is_sharp, is_light) {
            (true, false) => DARK,
            (true, true) => LIGHT,
            (false, false) => DARK + (LIGHT - DARK) * into_stripe / STRIPE,
            (false, true) => LIGHT - (LIGHT - DARK) * into_stripe / STRIPE,
        };
        value as u8
    };
    let row: Vec<u8> = (0..LONG_EDGE)
        .flat_map(|column| {
            let value = brightness(column);
            [value, value, value, 255]
        })
        .collect();
    let picture = RgbaImage {
        width: LONG_EDGE,
        height: SHORT_EDGE,
        pixels: row.repeat(SHORT_EDGE as usize),
    };
    encode_jpeg(&picture, 90).unwrap()
}

fn a_sharp_and_a_soft_photo() -> Stripes {
    let turn = wait_for_a_decoding_turn();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("photo0.jpg"), striped_jpeg(true)).unwrap();
    std::fs::write(folder.path().join("photo1.jpg"), striped_jpeg(false)).unwrap();
    let app = open_listed_folder(&folder, 2);
    Stripes {
        app,
        _folder: folder,
        _turn: turn,
    }
}

fn single_view_of_the_sharp_photo() -> Stripes {
    let mut app = a_sharp_and_a_soft_photo();
    app.type_text("e");
    app.wait_for_the_shown_picture();
    app
}

fn toggle_focus_peaking(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.apply(Action::ToggleFocusPeaking, transaction);
    });
    app.settle();
}

pub(super) fn drawn(app: &mut Harness, key: &str) -> Vec<Drawn> {
    let snapshot = app.runtime.frame_snapshot(1.0 / 60.0).snapshot;
    let elements = app.runtime.elements();
    let mut pushed: Vec<Option<[f32; 6]>> = Vec::new();
    let mut drawn = Vec::new();
    for (order, command) in snapshot.commands.into_iter().enumerate() {
        match command {
            PaintCommand::PushTransform(transform) => pushed.push(Some(transform)),
            PaintCommand::PushClip(_) | PaintCommand::PushOpacityGroup(_) => pushed.push(None),
            PaintCommand::Pop => {
                pushed.pop();
            }
            PaintCommand::Image {
                element_index: Some(index),
                rect,
                size_px,
                rgba8,
                ..
            } if elements[index].key.as_deref() == Some(key) => drawn.push(Drawn {
                order,
                rect,
                transforms: pushed.iter().flatten().copied().collect(),
                size: size_px,
                rgba: rgba8,
            }),
            _ => {}
        }
    }
    drawn
}

fn wait_for_the_drawn(app: &mut Harness, key: &str) -> Drawn {
    for () in attempts_until_given_up() {
        app.settle();
        if let Some(found) = drawn(app, key).pop() {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("timed out waiting for {key} to be drawn");
}

fn marked_edges(across_the_photo: impl Iterator<Item = f32>, tolerance: f32) -> Vec<usize> {
    let mut edges: Vec<usize> = across_the_photo
        .map(|fraction| {
            let column = fraction * LONG_EDGE as f32;
            let edge = (column / STRIPE as f32).round();
            assert!(
                (column - edge * STRIPE as f32).abs() <= tolerance,
                "a mark at column {column} is on no edge"
            );
            edge as usize
        })
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges
}

fn fractions_across(points: &[(f32, f32)], [left, _, width, _]: [f32; 4]) -> Vec<f32> {
    points.iter().map(|(x, _)| (x - left) / width).collect()
}

#[test]
fn focus_peaking_marks_the_edges_of_the_shown_picture() {
    let mut app = single_view_of_the_sharp_photo();
    assert!(!app.shows("peaking0"));

    toggle_focus_peaking(&mut app);
    let marks = wait_for_the_drawn(&mut app, "peaking0");
    let picture = wait_for_the_drawn(&mut app, "picture");

    assert!(marks.order > picture.order);
    assert_eq!(marks.rect, picture.rect);
    assert_eq!(marks.size, picture.size);
    let across = fractions_across(&marks.marked_points(), picture.rect);
    assert_eq!(marked_edges(across.into_iter(), NEAR_AT_FIT).len(), EDGES);
}

#[test]
fn turning_focus_peaking_off_drops_the_marks_and_remembers_the_choice() {
    let mut app = single_view_of_the_sharp_photo();
    toggle_focus_peaking(&mut app);
    wait_for_the_drawn(&mut app, "peaking0");
    assert!(app.saved_settings().contains("show_focus_peaking = true"));

    toggle_focus_peaking(&mut app);

    assert!(!app.shows("peaking0"));
    assert!(app.saved_settings().contains("show_focus_peaking = false"));
    let images = &app.state().loupe.images;
    assert!(images.values().all(|image| {
        let textures = &image.textures;
        textures.screen_marks.over(&textures.screen).is_none()
    }));
}

#[test]
fn f_turns_focus_peaking_on_and_off() {
    let mut app = single_view_of_the_sharp_photo();

    app.type_text("f");
    wait_for_the_drawn(&mut app, "peaking0");
    assert!(app.saved_settings().contains("show_focus_peaking = true"));
    app.type_text("f");

    assert!(!app.shows("peaking0"));
    assert!(app.saved_settings().contains("show_focus_peaking = false"));
}

#[test]
fn nothing_is_marked_while_the_crop_tool_is_open() {
    let mut app = single_view_of_the_sharp_photo();
    app.type_text("f");
    wait_for_the_drawn(&mut app, "peaking0");

    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
    assert!(!app.shows("peaking0"));
    app.type_text("ff");

    assert!(app.state().crop_tool().is_some());
    assert!(!app.shows("peaking0"));
    app.press(Key::Enter);
    wait_for_the_drawn(&mut app, "peaking0");
}

#[test]
fn an_f_typed_into_the_caption_is_text() {
    let mut app = single_view_of_the_sharp_photo();
    app.command_key('i');

    app.type_text("f");

    let caption = &app.state().inspector.editor(Field::Description).text;
    assert_eq!(caption.text, "f");
    assert!(!app.state().settings.general.show_focus_peaking);
}

#[test]
fn a_photo_stepped_to_is_marked_for_itself() {
    let mut app = single_view_of_the_sharp_photo();
    toggle_focus_peaking(&mut app);
    wait_for_the_drawn(&mut app, "peaking0");

    app.press(Key::Right);
    app.wait_for_the_shown_picture();
    let marks = wait_for_the_drawn(&mut app, "peaking1");

    assert!(!app.shows("peaking0"));
    assert!(marks.marked_points().is_empty());
}

#[test]
fn at_actual_size_the_marks_follow_the_full_size_pixels() {
    let mut app = single_view_of_the_sharp_photo();
    toggle_focus_peaking(&mut app);
    let fitted = wait_for_the_drawn(&mut app, "peaking0");

    app.type_text("z");
    app.wait_for_the_shown_picture();
    let zoomed = rect_of(&app, "zoomed-picture");
    let [left, _, width, _] = rect_of(&app, "detail0");
    for () in attempts_until_given_up() {
        app.settle();
        let layers = drawn(&mut app, "peaking0");
        if layers.len() == 1 && layers[0].size != fitted.size {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let marks = wait_for_the_drawn(&mut app, "peaking0");

    assert_eq!(drawn(&mut app, "peaking0").len(), 1);
    assert_eq!(
        marks.size[0],
        (width / zoomed[2] * LONG_EDGE as f32).round() as u32
    );
    assert_within_a_pixel((marks.rect[0], marks.rect[2]), (left, width));
    let across = fractions_across(&marks.marked_points(), zoomed);
    assert!(!marked_edges(across.into_iter(), NEAR_AT_ACTUAL_SIZE).is_empty());
}

#[test]
fn the_marks_turn_with_the_photo() {
    let mut app = single_view_of_the_sharp_photo();
    toggle_focus_peaking(&mut app);
    wait_for_the_drawn(&mut app, "peaking0");

    app.key_with(Key::Right, command());
    app.wait_for_the_shown_picture();
    let marks = wait_for_the_drawn(&mut app, "peaking0");
    let picture = wait_for_the_drawn(&mut app, "picture");

    assert_eq!(marks.rect, picture.rect);
    assert_eq!(marks.transforms, picture.transforms);
    // A quarter turn clockwise puts the left of the photo at the top, so the stripes lie level.
    let [left, top, width, height] = picture.rect;
    let (middle_y, shown_height) = (top + height / 2.0, width);
    let down: Vec<f32> = (marks.marked_points().iter())
        .map(|(x, y)| {
            assert!((x - (left + width / 2.0)).abs() <= height / 2.0 + 1.0);
            (y - (middle_y - shown_height / 2.0)) / shown_height
        })
        .collect();
    assert_eq!(marked_edges(down.into_iter(), NEAR_AT_FIT).len(), EDGES);
}

#[test]
fn in_compare_only_the_sharp_one_of_two_photos_is_marked_at_fit_and_zoomed_in() {
    let mut app = a_sharp_and_a_soft_photo();
    toggle_focus_peaking(&mut app);
    app.key_with(Key::Right, shift());
    app.type_text("v");

    let sharp_at_fit = wait_for_the_drawn(&mut app, &format!("peaking{SHARP}"));
    let soft_at_fit = wait_for_the_drawn(&mut app, &format!("peaking{SOFT}"));
    assert!(!sharp_at_fit.marked_points().is_empty());
    assert!(soft_at_fit.marked_points().is_empty());

    app.type_text("z");
    app.wait_until(
        "every pane's detail",
        State::every_pane_holds_the_detail_it_shows,
    );
    for () in attempts_until_given_up() {
        app.settle();
        let is_marked_anew = |app: &mut Harness, index: usize, at_fit: &Drawn| {
            let layers = drawn(app, &format!("peaking{index}"));
            layers.len() == 1 && layers[0].size != at_fit.size
        };
        if is_marked_anew(&mut app, SHARP, &sharp_at_fit)
            && is_marked_anew(&mut app, SOFT, &soft_at_fit)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let sharp_zoomed = wait_for_the_drawn(&mut app, &format!("peaking{SHARP}"));
    let soft_zoomed = wait_for_the_drawn(&mut app, &format!("peaking{SOFT}"));

    assert_ne!(sharp_zoomed.size, sharp_at_fit.size);
    assert!(!sharp_zoomed.marked_points().is_empty());
    assert!(soft_zoomed.marked_points().is_empty());
}
