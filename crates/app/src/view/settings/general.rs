use rune::{El, Tx, col};
use rune_kit::{SegmentedControl, Switch};

use super::setting_row;
use crate::settings::SortOrder;
use crate::state::State;
use crate::theme::{self, space, switch_kit};

const SORT_ORDERS: [SortOrder; 2] = [SortOrder::CaptureTime, SortOrder::Filename];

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
        .child(setting_row("Sort", sort_choice(state)))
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

fn sort_choice(state: &State) -> El {
    let selected = SORT_ORDERS
        .iter()
        .position(|&sort| sort == state.settings.general.sort);
    SegmentedControl::new(&["Capture time", "Filename"], selected)
        .label("Sort")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            if let Some(&sort) = SORT_ORDERS.get(picked) {
                state.sort_by(sort, transaction);
            }
        })
        .build(theme::segmented_kit())
}
