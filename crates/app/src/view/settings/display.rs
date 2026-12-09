use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Menu, MenuItem, Placement, Select, SelectAppearance};

use super::super::metadata::info_preview;
use super::super::name_cut::cut_to;
use super::setting_row_with_label_width;
use crate::settings::{MultipleFolders, NameKind, NameTruncation, SwitcherLimit};
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};
use crate::view::stops::ringed;

const SAMPLE_SHARE: f32 = 0.6;

pub(super) fn display_settings(state: &State, popups: &mut Vec<El>) -> El {
    col()
        .w_full()
        .gap(space::M)
        .child(display_row(
            "Multiple folders",
            multiple_folders_choice(state, popups),
        ))
        .child(display_row(
            "File name truncation",
            truncation_choice(state, NameKind::File, popups),
        ))
        .child(display_row(
            "Folder name truncation",
            truncation_choice(state, NameKind::Folder, popups),
        ))
        .child(display_row(
            "Folders in switcher",
            switcher_limit_choice(state, popups),
        ))
        .child(info_section(state))
}

fn info_section(state: &State) -> El {
    col()
        .w_full()
        .pt(space::L)
        .gap(space::M)
        .child(text("Info").font(type_::SECONDARY).color(colors().dim))
        .child(info_preview(state))
}

fn display_row(name: &'static str, control: El) -> El {
    setting_row_with_label_width(name, size::DISPLAY_SETTINGS_LABEL, control)
}

fn multiple_folders_choice(state: &State, popups: &mut Vec<El>) -> El {
    let names = MultipleFolders::ALL.map(MultipleFolders::name);
    let choice = Select::new("multiple-folders", &names)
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
        .build(kit(), popups);
    ringed_while_closed(choice, state.settings_window.multiple_folders_open)
}

fn switcher_limit_choice(state: &State, popups: &mut Vec<El>) -> El {
    let open = state.settings_window.switcher_limit_open;
    let current = state.settings.general.folders_in_switcher;
    let menu = Menu::new("switcher-limit-options")
        .label("Folders in switcher")
        .trigger(switcher_limit_trigger(current, open))
        .open(open)
        .min_width(size::SETTINGS_SELECT)
        .placement(Placement::BottomStart)
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_switcher_limit_menu();
        });
    SwitcherLimit::ALL
        .into_iter()
        .map(|limit| switcher_limit_option(limit, current))
        .fold(menu, Menu::item)
        .build(kit(), popups)
}

fn switcher_limit_trigger(current: SwitcherLimit, open: bool) -> El {
    let options = SwitcherLimit::ALL.map(SwitcherLimit::name);
    let trigger = Select::new("switcher-limit", &options)
        .appearance(SelectAppearance::Field)
        .width(size::SETTINGS_SELECT)
        .current(Some(current.name()))
        .label("Folders in switcher")
        .open(open)
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_switcher_limit_menu();
        })
        .trigger(kit());
    ringed_while_closed(trigger, open)
}

fn switcher_limit_option(limit: SwitcherLimit, current: SwitcherLimit) -> MenuItem {
    MenuItem::new(limit.name())
        .key(format!("switcher-limit-{}", limit.name().to_lowercase()))
        .checked(limit == current)
        .on_select_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.limit_the_switcher(limit);
        })
}

fn ringed_while_closed(trigger: El, open: bool) -> El {
    match open {
        true => trigger,
        false => ringed(trigger),
    }
}

fn truncation_choice(state: &State, names: NameKind, popups: &mut Vec<El>) -> El {
    let open = state.settings_window.truncation_menu == Some(names);
    let current = state.settings.general.truncation_of(names);
    let sample = state.name_sample(names);
    let menu = Menu::new(format!("{}-options", truncation_key(names)))
        .label(truncation_label(names))
        .trigger(truncation_trigger(names, current, open))
        .open(open)
        .min_width(size::SETTINGS_SELECT)
        .placement(Placement::BottomStart)
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_truncation_menu();
        });
    NameTruncation::ALL
        .into_iter()
        .map(|truncation| truncation_option(names, truncation, current, &sample))
        .fold(menu, Menu::item)
        .build(kit(), popups)
}

fn truncation_trigger(names: NameKind, current: NameTruncation, open: bool) -> El {
    let options = NameTruncation::ALL.map(NameTruncation::name);
    let trigger = Select::new(truncation_key(names), &options)
        .appearance(SelectAppearance::Field)
        .width(size::SETTINGS_SELECT)
        .current(Some(current.name()))
        .label(truncation_label(names))
        .open(open)
        .on_toggle_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_truncation_menu(names);
        })
        .trigger(kit());
    ringed_while_closed(trigger, open)
}

fn truncation_option(
    names: NameKind,
    truncation: NameTruncation,
    current: NameTruncation,
    sample: &str,
) -> MenuItem {
    let key = format!(
        "{}-{}",
        truncation_key(names),
        truncation.name().to_lowercase()
    );
    let shown = row()
        .w(size::TRUNCATION_OPTION)
        .gap(space::L)
        .center_y()
        .child(
            text(truncation.name())
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(spacer())
        .child(cut_sample(sample, truncation).key(format!("{key}-sample")));
    MenuItem::new("")
        .key(key)
        .a11y_label(truncation.name())
        .lead(shown)
        .checked(truncation == current)
        .on_select_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.truncate_names(names, truncation);
        })
}

fn cut_sample(sample: &str, truncation: NameTruncation) -> El {
    let shown = text(sample.to_owned())
        .w(sample_width(sample))
        .font(type_::MONO)
        .color(colors().dim);
    cut_to(shown, truncation)
}

fn sample_width(sample: &str) -> f32 {
    let full_width = sample.chars().count() as f32 * size::MONO_ADVANCE;
    (full_width * SAMPLE_SHARE).min(size::TRUNCATION_SAMPLE)
}

fn truncation_key(names: NameKind) -> &'static str {
    match names {
        NameKind::File => "file-name-truncation",
        NameKind::Folder => "folder-name-truncation",
    }
}

fn truncation_label(names: NameKind) -> &'static str {
    match names {
        NameKind::File => "File name truncation",
        NameKind::Folder => "Folder name truncation",
    }
}
