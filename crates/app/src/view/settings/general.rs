use rune::{El, Tx, col, text};
use rune_kit::{Button, ButtonVariant, SegmentedControl, Switch};

use super::setting_row;
use crate::build_info;
use crate::settings::SortOrder;
use crate::state::State;
use crate::theme::{self, colors, kit, space, switch_kit, type_};

pub(super) fn general_settings(state: &State) -> El {
    col()
        .w_full()
        .gap(space::M)
        .child(setting_row("Auto-advance", auto_advance_switch(state)))
        .child(setting_row("Show crop", show_crop_switch(state)))
        .child(setting_row(
            "Show focus point",
            show_focus_point_switch(state),
        ))
        .child(sort_setting(state))
        .child(setting_row("Version", version_text()))
        .child(setting_row("Diagnostics", copy_diagnostics_button()))
}

fn version_text() -> El {
    text(build_info::version_with_commit())
        .key("version")
        .font(type_::MONO)
        .color(colors().muted)
        .selectable(true)
}

fn copy_diagnostics_button() -> El {
    Button::new("Copy diagnostics")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.copy_diagnostics(transaction);
        })
        .build(kit())
        .key("copy-diagnostics")
}

fn show_crop_switch(state: &State) -> El {
    Switch::new(state.settings.general.show_crop)
        .label("Show crop")
        .hide_label()
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_show_crop();
        })
        .build(switch_kit())
        .key("show-crop-switch")
}

fn show_focus_point_switch(state: &State) -> El {
    Switch::new(state.settings.general.show_focus_point)
        .label("Show focus point")
        .hide_label()
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_show_focus_point();
        })
        .build(switch_kit())
        .key("show-focus-point-switch")
}

fn auto_advance_switch(state: &State) -> El {
    Switch::new(state.settings.general.auto_advance)
        .label("Auto-advance")
        .hide_label()
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_auto_advance();
        })
        .build(switch_kit())
        .key("auto-advance-switch")
}

fn sort_setting(state: &State) -> El {
    col()
        .w_full()
        .gap(space::M)
        .child(text("Sort").font(type_::BODY).color(colors().muted))
        .child(sort_choice(state))
}

fn sort_choice(state: &State) -> El {
    let selected = SortOrder::ALL
        .iter()
        .position(|&sort| sort == state.settings.general.sort);
    let names = SortOrder::ALL.map(SortOrder::name);
    SegmentedControl::new(&names, selected)
        .label("Sort")
        .width(None)
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            if let Some(&sort) = SortOrder::ALL.get(picked) {
                state.sort_by(sort, transaction);
            }
        })
        .build(theme::segmented_kit())
}
