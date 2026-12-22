use rune::{El, Tx, col, text};
use rune_kit::{Button, ButtonVariant, SegmentedControl, Switch};

use super::setting_row;
use crate::build_info;
use crate::settings::SortOrder;
use crate::state::State;
use crate::theme::{self, colors, kit, space, type_};
use crate::view::stops::{segment_stops, switch_stop};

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
        .child(setting_row(
            "Show focus peaking",
            show_focus_peaking_switch(state),
        ))
        .child(sort_setting(state))
        .child(setting_row("Reverse order", reverse_order_switch(state)))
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
    let button = Button::new("Copy diagnostics")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.copy_diagnostics(transaction);
        })
        .build(kit());
    button.key("copy-diagnostics")
}

fn show_crop_switch(state: &State) -> El {
    let switch = Switch::new(state.settings.general.show_crop)
        .label("Show crop")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_show_crop();
    };
    switch_stop("show-crop-switch", switch, toggle)
}

fn show_focus_point_switch(state: &State) -> El {
    let switch = Switch::new(state.settings.general.show_focus_point)
        .label("Show focus point")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_show_focus_point();
    };
    switch_stop("show-focus-point-switch", switch, toggle)
}

fn show_focus_peaking_switch(state: &State) -> El {
    let switch = Switch::new(state.settings.general.show_focus_peaking)
        .label("Show focus peaking")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_show_focus_peaking();
    };
    switch_stop("show-focus-peaking-switch", switch, toggle)
}

fn auto_advance_switch(state: &State) -> El {
    let switch = Switch::new(state.settings.general.auto_advance)
        .label("Auto-advance")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_auto_advance();
    };
    switch_stop("auto-advance-switch", switch, toggle)
}

fn reverse_order_switch(state: &State) -> El {
    let switch = Switch::new(state.settings.general.reverse_sort)
        .label("Reverse order")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_reverse_sort(transaction);
    };
    switch_stop("reverse-order-switch", switch, toggle)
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
    let control = SegmentedControl::new(&names, selected)
        .label("Sort")
        .width(None);
    segment_stops(control, "sort-choice", names.len(), pick_sort).build(theme::segmented_kit())
}

fn pick_sort(state: &mut State, picked: usize, transaction: &mut Tx) {
    transaction.instant();
    if let Some(&sort) = SortOrder::ALL.get(picked) {
        state.sort_by(sort, transaction);
    }
}
