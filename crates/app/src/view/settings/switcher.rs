use rune::{El, Tx, el, row};
use rune_kit::{ControlSize, FieldMetrics, Slider, TextInput};

use super::display::{display_row, section};
use crate::settings::SwitcherLimit;
use crate::state::{SWITCHER_LIMIT_BOX, SWITCHER_LIMIT_SLIDER, State};
use crate::theme::{kit, size, space};
use crate::view::stops::typing_stop;

const NUMBER_BOX_WIDTH: f32 = 52.0;
const DIGIT_ADVANCE: f32 = 7.2;
const LEADING_GAP: f32 = 6.0;

pub(super) fn switcher_section(state: &State) -> El {
    section("Switcher").child(display_row("Maximum", maximum_controls(state)))
}

fn maximum_controls(state: &State) -> El {
    row()
        .gap(space::L)
        .center_y()
        .child(limit_slider(state.settings.general.folders_in_switcher))
        .child(limit_box(state))
}

fn limit_slider(limit: SwitcherLimit) -> El {
    Slider::new(SWITCHER_LIMIT_SLIDER, limit.slider_position())
        .range(f32::from(SwitcherLimit::FEWEST)..=f32::from(SwitcherLimit::MOST))
        .step(1.0)
        .width(size::SETTINGS_SELECT - NUMBER_BOX_WIDTH - space::L)
        .control_size(ControlSize::Small)
        .label("Folders in switcher")
        .hide_label()
        .value_text(limit.name())
        .on_change_tx(|state: &mut State, position, _, transaction: &mut Tx| {
            transaction.instant();
            state.limit_the_switcher(SwitcherLimit::at_slider_position(position));
        })
        .build(kit())
}

fn limit_box(state: &State) -> El {
    let input = TextInput::new(&state.settings_window.switcher_limit)
        .label("Folders in switcher")
        .width(Some(NUMBER_BOX_WIDTH))
        .leading(el().w(offset_that_centres(
            &state.settings_window.switcher_limit.text,
        )))
        .on_edit(|state: &mut State| &mut state.settings_window.switcher_limit)
        .on_change(|state: &mut State, _: &mut Tx| state.apply_the_typed_switcher_limit())
        .on_submit(|state: &mut State, transaction: &mut Tx| {
            state.finish_typing_the_switcher_limit();
            transaction.blur();
        })
        .on_blur(|state: &mut State, _: &mut Tx| state.finish_typing_the_switcher_limit())
        .on_focus_change(|state: &mut State, focused, _: &mut Tx| {
            if !focused {
                state.finish_typing_the_switcher_limit();
            }
        })
        .build(kit());
    typing_stop(SWITCHER_LIMIT_BOX, input)
}

fn offset_that_centres(typed: &str) -> f32 {
    let digits = typed.chars().count().max(1) as f32;
    let text_start = (NUMBER_BOX_WIDTH - digits * DIGIT_ADVANCE) / 2.0;
    let default_start = FieldMetrics::kit(kit()).padding_x;
    (text_start - default_start - LEADING_GAP).max(0.0)
}
