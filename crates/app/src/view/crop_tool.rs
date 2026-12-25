use rune::{Cursor, Drag, El, Key, KeyEvent, Tx, col, el, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, NumberField, Placement,
    Select, Slider, TextInput,
};
use rune_theme_opencode::icons;

use super::single::unmarked_layers;
use super::turn_cursor::turn_cursor;
use crate::crop_frame::{MOST_STRAIGHTENING_DEGREES, Side};
use crate::crop_shape::{CropShape, CustomRatio};
use crate::crop_tool::{ANGLE_STEPS_PER_DEGREE, CropTool, Grip, OnStage, RatioEntry};
use crate::state::{PictureSources, State};
use crate::theme::{colors, kit, size, space, type_};
use crate::zoom_geometry::fitted_area;

pub(super) const ANGLE: &str = "crop-angle";
pub(super) const ANGLE_FIELD: &str = "crop-angle-field";
pub(super) const BAR: &str = "crop-bar";
pub(super) const RATIO: &str = "crop-ratio";

const TYPE_A_RATIO: &str = "Custom…";

pub(super) fn crop_stage(
    tool: &CropTool,
    pictures: PictureSources,
    index: usize,
    stage_size: [f32; 2],
    label: Option<String>,
) -> El {
    let shown = tool.on_stage(fitted_area(stage_size));
    let stage = el()
        .key("crop-stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_rounded(0.0)
        .on_layout(|state: &mut State, rect| state.window.resize_stage(rect[2], rect[3]))
        .child(turned_photo(tool, pictures, index, &shown))
        .children(dimmed_surround(stage_size, &shown))
        .children(turning_zones(stage_size, &shown))
        .child(frame(tool, &shown))
        .children(tool.is_being_dragged().then(|| thirds(&shown)))
        .children(corner_marks(&shown))
        .children(grips(&shown));
    match label {
        Some(label) => stage.label(label),
        None => stage,
    }
}

fn on_tool(state: &mut State, change: impl FnOnce(&mut CropTool)) {
    if let Some(tool) = state.cropping.tool_mut() {
        change(tool);
    }
}

fn drag_by(grip: Grip) -> impl Fn(&mut State, &mut Drag, &mut Tx) {
    move |state: &mut State, drag: &mut Drag, transaction: &mut Tx| {
        transaction.instant();
        let area = fitted_area(state.window.stage_size());
        state.change_crop_shape(|tool, _| tool.follow(grip, drag, area));
    }
}

fn turned_photo(tool: &CropTool, pictures: PictureSources, index: usize, shown: &OnStage) -> El {
    let ([left, top], [width, height]) = (shown.picture_origin, shown.picture_size);
    let area = el()
        .key("crop-picture")
        .absolute(left, top)
        .size(width, height);
    unmarked_layers(pictures, index, area, [width, height]).rotate(tool.turn().to_radians())
}

fn dimmed_surround([stage_width, stage_height]: [f32; 2], shown: &OnStage) -> [El; 4] {
    let ([left, top], [width, height]) = (shown.frame_origin, shown.frame_size);
    let (right, bottom) = (left + width, top + height);
    let dimmed = |left: f32, top: f32, width: f32, height: f32| {
        el().absolute(left, top)
            .size(width.max(0.0), height.max(0.0))
            .fill(colors().scrim)
    };
    [
        dimmed(0.0, 0.0, stage_width, top),
        dimmed(0.0, bottom, stage_width, stage_height - bottom),
        dimmed(0.0, top, left, height),
        dimmed(right, top, stage_width - right, height),
    ]
}

fn frame(tool: &CropTool, shown: &OnStage) -> El {
    let ([left, top], [width, height]) = (shown.frame_origin, shown.frame_size);
    el().key("crop-frame")
        .absolute(left, top)
        .size(width, height)
        .border(size::CROP_LINE, colors().crop_line)
        .label("Crop frame")
        .cursor(match tool.draws() {
            true => Cursor::Crosshair,
            false => Cursor::Move,
        })
        .on_drag(drag_by(Grip::Move))
}

fn thirds(shown: &OnStage) -> El {
    let ([left, top], [width, height]) = (shown.frame_origin, shown.frame_size);
    let line = |left: f32, top: f32, width: f32, height: f32| {
        el().absolute(left, top)
            .size(width, height)
            .fill(colors().crop_line)
    };
    let lines = [1.0 / 3.0, 2.0 / 3.0].into_iter().flat_map(|share| {
        [
            line(width * share, 0.0, size::HAIRLINE, height),
            line(0.0, height * share, width, size::HAIRLINE),
        ]
    });
    el().key("crop-thirds")
        .absolute(left, top)
        .size(width, height)
        .children(lines)
}

fn corner_marks(shown: &OnStage) -> Vec<El> {
    let ([left, top], [width, height]) = (shown.frame_origin, shown.frame_size);
    let length = size::CROP_CORNER.min(width / 2.0).min(height / 2.0);
    let thickness = size::CROP_CORNER_LINE;
    let bar = |left: f32, top: f32, width: f32, height: f32| {
        el().absolute(left, top)
            .size(width, height)
            .fill(colors().text)
    };
    let at_both_ends = |start: f32, extent: f32, part: f32| [start, start + extent - part];
    let flat = at_both_ends(left, width, length)
        .into_iter()
        .flat_map(|across| {
            at_both_ends(top, height, thickness).map(|down| bar(across, down, length, thickness))
        });
    let upright = at_both_ends(left, width, thickness)
        .into_iter()
        .flat_map(|across| {
            at_both_ends(top, height, length).map(|down| bar(across, down, thickness, length))
        });
    flat.chain(upright).collect()
}

const SIDES: [(i8, i8, &str, Cursor); 8] = [
    (0, -1, "Top side", Cursor::ResizeRow),
    (0, 1, "Bottom side", Cursor::ResizeRow),
    (-1, 0, "Left side", Cursor::ResizeColumn),
    (1, 0, "Right side", Cursor::ResizeColumn),
    (-1, -1, "Top left corner", Cursor::ResizeNwse),
    (1, -1, "Top right corner", Cursor::ResizeNesw),
    (-1, 1, "Bottom left corner", Cursor::ResizeNesw),
    (1, 1, "Bottom right corner", Cursor::ResizeNwse),
];

fn grips(shown: &OnStage) -> impl Iterator<Item = El> {
    let ([left, top], [width, height]) = (shown.frame_origin, shown.frame_size);
    let reach = size::CROP_GRIP;
    let span = move |side: i8, start: f32, length: f32| match side {
        -1 => (start - reach / 2.0, reach),
        1 => (start + length - reach / 2.0, reach),
        _ => (start + reach / 2.0, (length - reach).max(0.0)),
    };
    SIDES.into_iter().map(move |(across, down, name, cursor)| {
        let (grip_left, grip_width) = span(across, left, width);
        let (grip_top, grip_height) = span(down, top, height);
        el().key(name)
            .absolute(grip_left, grip_top)
            .size(grip_width, grip_height)
            .label(name)
            .cursor(cursor)
            .on_drag(drag_by(Grip::Side(Side { across, down })))
    })
}

fn turning_zones(
    [stage_width, stage_height]: [f32; 2],
    shown: &OnStage,
) -> impl Iterator<Item = El> + use<'_> {
    let lengths = move |frame_start: f32, frame_length: f32, whole: f32| {
        move |side: i8| match side {
            -1 => frame_start.max(0.0),
            1 => (whole - frame_start - frame_length).max(0.0),
            _ => frame_length,
        }
    };
    let ([left, top], [width, height]) = (shown.frame_origin, shown.frame_size);
    let width_of = lengths(left, width, stage_width);
    let height_of = lengths(top, height, stage_height);
    SIDES.into_iter().map(move |(across, down, name, _)| {
        let side = Side { across, down };
        let [left, top] = shown.origin_of_what_lies_beyond(side);
        el().key(format!("Turn at {name}"))
            .absolute(left, top)
            .size(width_of(across), height_of(down))
            .cursor(turn_cursor(across, down))
            .on_drag(drag_by(Grip::Turn(side)))
    })
}

pub(super) fn crop_bar(
    tool: &CropTool,
    saved: &[CustomRatio],
    holds_a_crop: bool,
    [width, stage_height]: [f32; 2],
) -> El {
    let mut popups = Vec::new();
    let shapes = match &tool.ratio_entry {
        Some(entry) => ratio_field(entry),
        None => shape_select(tool, saved, stage_height, &mut popups),
    };
    let is_saved = matches!(tool.shape(), CropShape::Custom(_));
    let picked = row()
        .key("crop-picked")
        .center_y()
        .child(shapes)
        .children(is_saved.then(remove_ratio));
    let shaping_width = shaping_width(tool.shape(), holds_a_crop);
    let one_row_from = size::CROP_ONE_ROW.max(shaping_width + size::CROP_ONE_ROW_BESIDE_SHAPING);
    let two_rows_from = size::CROP_TWO_ROWS.max(shaping_width + size::CROP_TWO_ROWS_BESIDE_SHAPING);
    let clipboard = group("crop-clipboard")
        .child(copy())
        .children(holds_a_crop.then(paste));
    let shape = group("crop-shaping").child(picked).child(swap());
    let (shape, clipboard_row) = match width >= shaping_width + 2.0 * size::SHEET_PAD {
        true => (shape.child(clipboard), None),
        false => (shape, Some(bar_row("crop-clipboard-row").child(clipboard))),
    };
    let finish = group("crop-finishing").child(reset()).child(done());
    let rows = match width {
        width if width >= one_row_from => vec![
            bar_row("crop-row")
                .child(shape)
                .child(angle(tool))
                .child(spacer())
                .child(cut_size(tool))
                .child(finish),
        ],
        width if width >= two_rows_from => vec![
            bar_row("crop-first-row")
                .child(shape)
                .child(spacer())
                .child(finish),
            bar_row("crop-second-row")
                .child(angle(tool))
                .child(spacer())
                .child(cut_size(tool)),
        ],
        _ => [
            Some(bar_row("crop-first-row").child(shape)),
            clipboard_row,
            Some(bar_row("crop-second-row").child(angle(tool))),
            Some(
                bar_row("crop-third-row")
                    .child(cut_size(tool))
                    .child(spacer())
                    .child(finish),
            ),
        ]
        .into_iter()
        .flatten()
        .collect(),
    };
    col()
        .key(BAR)
        .w_full()
        .px(size::SHEET_PAD)
        .py(space::XS)
        .gap(space::S)
        .children(rows)
        .children(popups)
}

fn shaping_width(shape: CropShape, holds_a_crop: bool) -> f32 {
    let characters = shape.label().chars().count() as f32;
    let name = characters * size::CROP_RATIO_CHARACTER + size::CROP_SHAPE_AROUND_NAME;
    let remove = match shape {
        CropShape::Custom(_) => size::CROP_REMOVE_RATIO,
        _ => 0.0,
    };
    let buttons = match holds_a_crop {
        true => 3.0,
        false => 2.0,
    };
    name.max(size::CROP_RATIO_FIELD) + remove + buttons * size::CROP_BUTTON_AND_GAP
}

fn bar_row(key: &'static str) -> El {
    row().key(key).w_full().gap(space::S).center_y()
}

fn group(key: &'static str) -> El {
    row().key(key).gap(space::S).center_y()
}

fn shape_select(
    tool: &CropTool,
    saved: &[CustomRatio],
    room_above: f32,
    popups: &mut Vec<El>,
) -> El {
    let saved = saved.iter().copied().map(CropShape::Custom);
    let shapes: Vec<CropShape> = CropShape::NAMED.into_iter().chain(saved).collect();
    let labels: Vec<String> = shapes
        .iter()
        .map(|shape| shape.label())
        .chain([TYPE_A_RATIO.to_owned()])
        .collect();
    let current = tool.shape().label();
    let select = Select::new("crop-shape-select", &labels)
        .current(Some(&current))
        .label("Shape")
        .open(tool.shape_menu_is_open)
        .max_height(room_above)
        .placement(Placement::BottomStart)
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            on_tool(state, CropTool::toggle_shape_menu);
        })
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            on_tool(state, CropTool::close_shape_menu);
        })
        .on_choose(|state: &mut State, chosen, transaction: &mut Tx| {
            transaction.instant();
            match chosen {
                TYPE_A_RATIO => {
                    on_tool(state, CropTool::start_typing_a_ratio);
                    transaction.focus(RATIO, true);
                }
                label => state.change_crop_shape(|tool, _| {
                    tool.choose_shape(CropShape::from(label.to_owned()));
                    true
                }),
            }
        })
        .build(kit(), popups);
    el().key("crop-shape").child(select)
}

fn ratio_field(entry: &RatioEntry) -> El {
    TextInput::new(&entry.text)
        .label("Ratio")
        .placeholder("7:5")
        .invalid(entry.was_refused)
        .width(Some(size::CROP_RATIO_FIELD))
        .on_edit_opt(|state: &mut State| state.cropping.tool_mut()?.ratio_text_mut())
        .on_change(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            on_tool(state, CropTool::note_typing_of_the_ratio);
        })
        .on_submit(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            let mut is_chosen = false;
            state.change_crop_shape(|tool, settings| {
                is_chosen = tool.choose_typed_ratio(settings);
                is_chosen
            });
            if is_chosen {
                transaction.blur();
            }
        })
        .build(kit())
        .key(RATIO)
}

fn remove_ratio() -> El {
    IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Remove saved ratio")
        .help("Remove saved ratio")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.change_crop_shape(CropTool::remove_saved_ratio);
        })
        .build(kit())
        .key("crop-remove-ratio")
}

fn angle(tool: &CropTool) -> El {
    let degrees = tool.turn();
    let slider = Slider::new(ANGLE, degrees)
        .range(-MOST_STRAIGHTENING_DEGREES..=MOST_STRAIGHTENING_DEGREES)
        .step(ANGLE_STEPS_PER_DEGREE.recip())
        .fill()
        .control_size(ControlSize::Mini)
        .label("Angle")
        .hide_label()
        .value_text(format!("{degrees:.1}°"))
        .on_change_tx(|state: &mut State, degrees, done, transaction: &mut Tx| {
            transaction.instant();
            on_tool(state, |tool| tool.slide_angle(degrees, !done));
        })
        .build(kit())
        .on_double_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            on_tool(state, |tool| tool.slide_angle(0.0, false));
        });
    let level = el()
        .w(size::CROP_ANGLE_SLIDER)
        .shrink()
        .min_w(0.0)
        .child(slider);
    group("crop-straighten")
        .shrink()
        .min_w(0.0)
        .child(level)
        .child(angle_field(tool))
}

fn angle_field(tool: &CropTool) -> El {
    let most = f64::from(MOST_STRAIGHTENING_DEGREES);
    NumberField::new(&tool.angle_field)
        .label("Angle in degrees")
        .range(-most..=most)
        .step(f64::from(ANGLE_STEPS_PER_DEGREE.recip()))
        .decimals(1)
        .fixed_decimals(true)
        .alternate_decimal_separator(',')
        .allow_empty(false)
        .select_all_on_focus(true)
        .suffix("°")
        .width(Some(size::CROP_ANGLE_FIELD))
        .controlled_value(Some(f64::from(tool.turn())))
        .on_edit_opt(|state: &mut State| Some(&mut state.cropping.tool_mut()?.angle_field))
        .on_change_tx(|state: &mut State, degrees, transaction: &mut Tx| {
            transaction.instant();
            if let Some(degrees) = degrees {
                on_tool(state, |tool| tool.straighten(degrees as f32));
            }
        })
        .on_key(|_: &mut State, event: &KeyEvent, transaction: &mut Tx| {
            let is_finished = event.key == Key::Enter;
            if is_finished {
                transaction.blur();
            }
            is_finished
        })
        .build(kit())
        .key(ANGLE_FIELD)
}

fn cut_size(tool: &CropTool) -> El {
    let [width, height] = tool.cut_size();
    text(format!("{width} × {height}"))
        .key("crop-size")
        .font(type_::MONO)
        .color(colors().muted)
}

fn swap() -> El {
    quiet_button("Swap", "crop-swap", |state, _| {
        state.change_crop_shape(|tool, _| {
            tool.swap();
            true
        });
    })
}

fn copy() -> El {
    quiet_button("Copy", "crop-copy", |state, transaction| {
        // why: Rune moves a removed button's focus to the caption, where typing would land, and
        // a focused button takes the Enter which keeps the crop.
        transaction.blur();
        state.copy_crop();
    })
}

fn paste() -> El {
    quiet_button("Paste", "crop-paste", |state, transaction| {
        transaction.blur();
        state.paste_crop_into_the_tool();
    })
}

fn reset() -> El {
    quiet_button("Reset", "crop-reset", |state, _| {
        on_tool(state, CropTool::reset)
    })
}

fn quiet_button(label: &str, key: &str, press: fn(&mut State, &mut Tx)) -> El {
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            press(state, transaction);
        })
        .build(kit())
        .key(key.to_owned())
}

fn done() -> El {
    Button::new("Done")
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Small)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.keep_open_crop();
        })
        .build(kit())
        .key("crop-done")
}
