use std::path::Path;

use rune::{El, ScrollSpec, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::caption_start::caption_start_settings;
use super::{setting_row, unlabelled_row};
use crate::state::{DialogPlace, MetadataTools, SettingsWindow, State, titled};
use crate::template_name::template_name;
use crate::theme::{colors, kit, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

pub(super) fn metadata_settings(state: &State, window: &SettingsWindow) -> El {
    overlay_scrolled(
        col()
            .key("metadata-settings")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .gap(space::L)
            .child(setting_row(
                "Template",
                template_choice(&state.metadata_tools),
            ))
            .children(caption_start_settings(state, window))
            .child(setting_row("Code files", add_code_file_button()))
            .children(
                state
                    .settings
                    .code_replacement_files
                    .iter()
                    .enumerate()
                    .map(|(position, file)| code_file_row(position, file)),
            ),
    )
}

fn template_choice(metadata_tools: &MetadataTools) -> El {
    let template = metadata_tools.active_template_file.as_deref();
    let clear = template.map(|_| {
        let clear = remove_button("Remove template")
            .on_press(|state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.set_metadata_template(None);
            })
            .build(kit());
        clear.key("template-clear")
    });
    let browse = browse_button("Browse")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            choose_file(state, transaction, "Metadata template", |state, file| {
                state.set_metadata_template(Some(file));
            });
        })
        .build(kit())
        .key("template-browse");
    let edit = browse_button("Edit")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.edit_active_template(transaction);
        })
        .build(kit())
        .key("template-edit");
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(template_text(template).key("template-path"))
        .children(clear)
        .child(edit)
        .child(browse)
}

fn add_code_file_button() -> El {
    let add = browse_button("Add")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            choose_file(state, transaction, "Code replacements", |state, file| {
                state.add_code_replacement_file(file);
            });
        })
        .build(kit())
        .key("code-file-add");
    row().grow(1.0).center_y().child(spacer()).child(add)
}

fn code_file_row(position: usize, file: &Path) -> El {
    let remove = remove_button("Remove code file")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_code_replacement_file(position);
        })
        .build(kit())
        .key(format!("code-file-remove{position}"));
    unlabelled_row().child(path_text(Some(file))).child(remove)
}

fn template_text(template: Option<&Path>) -> El {
    let (shown, ink) = match template {
        Some(template) => (template_name(template), colors().text),
        None => ("—".to_owned(), colors().dim),
    };
    text(shown)
        .grow(1.0)
        .min_w(0.0)
        .truncate()
        .font(type_::BODY)
        .color(ink)
}

fn path_text(file: Option<&Path>) -> El {
    let (shown, ink) = match file {
        Some(file) => (photorig_core::path::display_path(file), colors().text),
        None => ("—".to_owned(), colors().dim),
    };
    text(shown)
        .grow(1.0)
        .min_w(0.0)
        .truncate()
        .font(type_::MONO)
        .color(ink)
}

fn browse_button(label: &'static str) -> Button {
    Button::new(label).variant(ButtonVariant::Neutral)
}

fn remove_button(label: &'static str) -> IconButton {
    IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label(label)
}

fn choose_file(
    state: &State,
    transaction: &mut Tx,
    title: &str,
    use_file: fn(&mut State, std::path::PathBuf),
) {
    state.ask_for_file(
        DialogPlace::SetupFiles,
        titled(title),
        transaction,
        move |state, file, _| use_file(state, file),
    );
}
