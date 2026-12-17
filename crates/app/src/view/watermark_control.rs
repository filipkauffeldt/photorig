use rune::{El, Tx, col, el, row, text};
use rune_kit::{ControlSize, SegmentedControl, Slider, TextInput};

use super::send_options::{PathControl, labelled_row, path_control, switch};
use super::stops::{ringed, segment_stops, typing_stop};
use crate::send::GridPosition;
use crate::state::{DraftSlot, MarkKind, SendOptionsDraft, State, WatermarkChoice};
use crate::theme::{self, colors, kit, size, space, type_};

const MARK_KINDS: [MarkKind; 2] = [MarkKind::Logo, MarkKind::Text];

pub(super) fn watermark_rows(draft: &SendOptionsDraft, slot: DraftSlot) -> Vec<El> {
    let choice = &draft.watermark;
    let mut rows = vec![labelled_row("Watermark", mark_control(choice, slot))];
    if choice.enabled {
        rows.push(placement_row(choice, slot));
    }
    rows
}

fn mark_control(choice: &WatermarkChoice, slot: DraftSlot) -> El {
    let toggle = switch(
        "Watermark",
        "send-watermark-toggle",
        choice.enabled,
        slot,
        |draft| draft.watermark.toggle(),
    );
    let kind = choice.enabled.then(|| kind_choice(choice, slot));
    let source = choice.enabled.then(|| match choice.kind {
        MarkKind::Logo => logo_control(choice, slot),
        MarkKind::Text => text_control(choice, slot),
    });
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::L)
        .center_y()
        .child(toggle)
        .children(kind)
        .children(source)
}

fn kind_choice(choice: &WatermarkChoice, slot: DraftSlot) -> El {
    let selected = MARK_KINDS.iter().position(|&kind| kind == choice.kind);
    let labels = ["Logo", "Text"];
    let control = SegmentedControl::new(&labels, selected)
        .label("Watermark kind")
        .fit();
    let pick = move |state: &mut State, picked: usize, transaction: &mut Tx| {
        transaction.instant();
        if let Some(&kind) = MARK_KINDS.get(picked)
            && let Some(draft) = state.send_draft_mut(slot)
        {
            draft.watermark.kind = kind;
        }
    };
    segment_stops(control, "send-watermark-kind", labels.len(), pick)
        .build(theme::segmented_kit())
        .key("send-watermark-kind")
}

fn logo_control(choice: &WatermarkChoice, slot: DraftSlot) -> El {
    let chosen = choice
        .logo
        .as_ref()
        .and_then(|logo| logo.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    path_control(
        PathControl {
            chosen,
            font: type_::SECONDARY,
            choose_key: "send-watermark-logo",
            clear_key: "send-watermark-logo-clear",
            label: "Logo",
        },
        move |state: &mut State, transaction: &mut Tx| {
            state.choose_watermark_logo(slot, transaction)
        },
        move |state: &mut State| {
            if let Some(draft) = state.send_draft_mut(slot) {
                draft.watermark.logo = None;
            }
        },
    )
}

fn text_control(choice: &WatermarkChoice, slot: DraftSlot) -> El {
    let input = TextInput::new(&choice.text)
        .label("Watermark text")
        .width(None)
        .on_edit_opt(move |state: &mut State| {
            state
                .send_draft_mut(slot)
                .map(|draft| &mut draft.watermark.text)
        })
        .build(kit());
    typing_stop("send-watermark-text", input)
        .grow(1.0)
        .min_w(0.0)
}

fn placement_row(choice: &WatermarkChoice, slot: DraftSlot) -> El {
    let sliders = col()
        .gap(space::M)
        .child(percent_slider(
            PercentSlider {
                key: "send-watermark-size",
                name: "Size",
                percent: choice.size_percent,
            },
            move |draft: &mut SendOptionsDraft, percent| draft.watermark.set_size(percent),
            slot,
        ))
        .child(percent_slider(
            PercentSlider {
                key: "send-watermark-opacity",
                name: "Opacity",
                percent: choice.opacity_percent,
            },
            move |draft: &mut SendOptionsDraft, percent| draft.watermark.set_opacity(percent),
            slot,
        ));
    row()
        .w_full()
        .gap(space::L)
        .child(el().w(size::SETTINGS_LABEL))
        .child(
            row()
                .grow(1.0)
                .gap(space::XL)
                .center_y()
                .child(position_grid(choice.position, slot))
                .child(sliders),
        )
}

fn position_grid(chosen: GridPosition, slot: DraftSlot) -> El {
    let rows = (0..3).map(|grid_row| {
        row().gap(size::WATERMARK_CELL_GAP).children(
            GridPosition::ALL
                .into_iter()
                .filter(move |position| position.row() == grid_row)
                .map(move |position| position_cell(position, chosen, slot)),
        )
    });
    col()
        .gap(size::WATERMARK_CELL_GAP)
        .role("radiogroup")
        .label("Watermark position")
        .children(rows)
}

fn position_cell(position: GridPosition, chosen: GridPosition, slot: DraftSlot) -> El {
    let fill = match position == chosen {
        true => colors().text,
        false => colors().line_strong,
    };
    ringed(el())
        .key(format!("send-watermark-cell-{}", position_index(position)))
        .size(size::WATERMARK_CELL, size::WATERMARK_CELL)
        .radius(size::CHIP_RADIUS / 2.0)
        .fill(fill)
        .role("radio")
        .label(position_name(position))
        .focusable(true)
        .keyboard_focus_only()
        .hover_fill(colors().muted)
        .hit()
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            if let Some(draft) = state.send_draft_mut(slot) {
                draft.watermark.position = position;
            }
        })
}

fn position_index(position: GridPosition) -> u32 {
    position.row() * 3 + position.column()
}

fn position_name(position: GridPosition) -> &'static str {
    match position {
        GridPosition::TopLeft => "Top left",
        GridPosition::Top => "Top",
        GridPosition::TopRight => "Top right",
        GridPosition::Left => "Left",
        GridPosition::Center => "Center",
        GridPosition::Right => "Right",
        GridPosition::BottomLeft => "Bottom left",
        GridPosition::Bottom => "Bottom",
        GridPosition::BottomRight => "Bottom right",
    }
}

struct PercentSlider {
    key: &'static str,
    name: &'static str,
    percent: u8,
}

fn percent_slider(
    slider: PercentSlider,
    set: fn(&mut SendOptionsDraft, f32),
    slot: DraftSlot,
) -> El {
    let control = Slider::new(slider.key, f32::from(slider.percent))
        .range(1.0..=100.0)
        .step(1.0)
        .width(size::QUALITY_SLIDER)
        .control_size(ControlSize::Mini)
        .label(slider.name)
        .hide_label()
        .value_text(format!("{}%", slider.percent))
        .on_change_tx(move |state: &mut State, percent, _, transaction: &mut Tx| {
            transaction.instant();
            if let Some(draft) = state.send_draft_mut(slot) {
                set(draft, percent);
            }
        })
        .build(kit());
    row()
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::WATERMARK_PERCENT).child(
                text(slider.name)
                    .font(type_::SECONDARY)
                    .color(colors().muted),
            ),
        )
        .child(control)
        .child(
            text(format!("{}%", slider.percent))
                .font(type_::MONO)
                .color(colors().muted),
        )
}
