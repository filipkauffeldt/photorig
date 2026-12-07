mod caption_start;
mod display;
mod editor;
mod general;
mod ingest;
mod keyboard;
mod metadata;
mod upload;

use rune::{El, Icon, Tx, col, el, row, spacer, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::sidebar::navigation_row;
use crate::state::{SettingsTab, State};
use crate::theme::{colors, kit, size, space, type_};

const TABS: [(SettingsTab, &str, &str, &Icon); 7] = [
    (
        SettingsTab::General,
        "General",
        "tab-general",
        &icons::SLIDERS,
    ),
    (
        SettingsTab::Display,
        "Display",
        "tab-display",
        &icons::MONITOR,
    ),
    (
        SettingsTab::Ingest,
        "Ingest",
        "tab-ingest",
        &icons::DOWNLOAD,
    ),
    (
        SettingsTab::Metadata,
        "Metadata",
        "tab-metadata",
        &icons::EDIT,
    ),
    (
        SettingsTab::Keyboard,
        "Keyboard",
        "tab-keyboard",
        &icons::KEYBOARD,
    ),
    (
        SettingsTab::Upload,
        "Upload",
        "tab-upload",
        &icons::ARROW_UP,
    ),
    (
        SettingsTab::Editor,
        "Editor",
        "tab-editor",
        &icons::OPEN_FILE,
    ),
];

pub(super) fn settings_dialog(state: &State, popups: &mut Vec<El>) -> El {
    let (width, height) = size::DIALOG;
    row()
        .key("settings")
        .size(width, height)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(tab_list(state))
        .child(el().w(size::HAIRLINE).h_full().fill(colors().line))
        .child(tab_page(state, popups))
}

fn tab_list(state: &State) -> El {
    col()
        .w(size::DIALOG_TABS)
        .h_full()
        .px(space::L)
        .py(space::L)
        .gap(space::XXS)
        .children(TABS.map(|(tab, name, key, glyph)| {
            let entry = navigation_row(glyph, name, None).key(key).on_press_tx(
                move |state: &mut State, transaction: &mut Tx| {
                    transaction.instant();
                    state.show_settings_tab(tab);
                },
            );
            match state.settings_window.tab == tab {
                true => entry.fill(colors().raised),
                false => entry,
            }
        }))
}

fn tab_page(state: &State, popups: &mut Vec<El>) -> El {
    let page = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .child(page_header(state.settings_window.tab));
    match state.settings_window.tab {
        SettingsTab::General => page.child(general::general_settings(state)),
        SettingsTab::Display => page.child(display::display_settings(state, popups)),
        SettingsTab::Keyboard => page.child(keyboard::keyboard_settings(state)),
        SettingsTab::Editor => page.child(editor::editor_settings(state)),
        SettingsTab::Metadata => page.child(metadata::metadata_settings(state)),
        SettingsTab::Ingest => page.child(ingest::ingest_settings(state)),
        SettingsTab::Upload => page.child(upload::upload_settings(state)),
    }
}

fn page_header(shown: SettingsTab) -> El {
    let title = TABS
        .iter()
        .find(|(tab, ..)| *tab == shown)
        .map_or("", |(_, name, ..)| name);
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close settings")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key("close-settings");
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .center_y()
        .child(text(title).font(type_::TITLE).color(colors().text))
        .child(spacer())
        .child(close)
}

fn setting_row(name: &'static str, control: El) -> El {
    setting_row_with_label_width(name, size::SETTINGS_LABEL, control)
}

fn setting_row_with_label_width(name: &'static str, label_width: f32, control: El) -> El {
    let label = el().child(text(name).font(type_::BODY).color(colors().muted));
    labelled_row_with_label_width(label, label_width).child(control)
}

fn unlabelled_row() -> El {
    labelled_row(el())
}

fn labelled_row(label: El) -> El {
    labelled_row_with_label_width(label, size::SETTINGS_LABEL)
}

fn labelled_row_with_label_width(label: El, label_width: f32) -> El {
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(label.w(label_width))
}
