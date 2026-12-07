use rune::{El, Tx, col, text};
use rune_kit::{Button, ButtonVariant, SegmentedControl, Select, SelectAppearance, Switch};

use super::setting_row;
use crate::build_info;
use crate::settings::{MultipleFolders, SortOrder};
use crate::state::State;
use crate::theme::{self, colors, kit, size, space, switch_kit, type_};

pub(super) fn general_settings(state: &State, popups: &mut Vec<El>) -> El {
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
        .child(setting_row(
            "Multiple folders",
            multiple_folders_choice(state, popups),
        ))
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

fn multiple_folders_choice(state: &State, popups: &mut Vec<El>) -> El {
    let names = MultipleFolders::ALL.map(MultipleFolders::name);
    Select::new("multiple-folders", &names)
        .appearance(SelectAppearance::Field)
        .width(size::SETTINGS_SELECT)
        .menu_width(size::SETTINGS_SELECT)
        .current(Some(state.settings.general.multiple_folders.name()))
        .label("Multiple folders")
        .open(state.settings_window.multiple_folders_open)
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_multiple_folders_menu();
        })
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_multiple_folders_menu();
        })
        .on_choose(|state: &mut State, chosen, transaction: &mut Tx| {
            transaction.instant();
            let picked = (MultipleFolders::ALL.into_iter()).find(|mode| mode.name() == chosen);
            if let Some(mode) = picked {
                state.show_multiple_folders(mode, transaction);
            }
        })
        .build(kit(), popups)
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
