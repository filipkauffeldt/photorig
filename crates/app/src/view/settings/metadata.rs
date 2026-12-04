use std::path::Path;

use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use super::caption_start::caption_start_settings;
use super::{setting_row, unlabelled_row};
use crate::state::State;
use crate::template_name::template_name;
use crate::theme::{colors, kit, space, type_};

pub(super) fn metadata_settings(state: &State) -> El {
    col()
        .key("metadata-settings")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(space::L)
        .child(setting_row("Template", template_choice(state)))
        .children(caption_start_settings(state))
        .child(setting_row("Code files", add_code_file_button()))
        .children(
            state
                .settings
                .code_replacement_files
                .iter()
                .enumerate()
                .map(|(position, file)| code_file_row(position, file)),
        )
}

fn template_choice(state: &State) -> El {
    let template = state.settings.metadata_template.as_deref();
    let clear = template.map(|_| {
        remove_button("Remove template")
            .on_press_tx(|state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.set_metadata_template(None);
            })
            .build(kit())
            .key("template-clear")
    });
    let browse = browse_button("Browse")
        .on_press_tx(|_: &mut State, transaction: &mut Tx| {
            choose_file(transaction, "Metadata template", |state, file| {
                state.set_metadata_template(Some(file));
            });
        })
        .build(kit())
        .key("template-browse");
    let edit = browse_button("Edit")
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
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
        .on_press_tx(|_: &mut State, transaction: &mut Tx| {
            choose_file(transaction, "Code replacements", |state, file| {
                state.add_code_replacement_file(file);
            });
        })
        .build(kit())
        .key("code-file-add");
    row().grow(1.0).center_y().child(spacer()).child(add)
}

fn code_file_row(position: usize, file: &Path) -> El {
    let remove = remove_button("Remove code file")
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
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
        Some(file) => (cull_core::path::display_path(file), colors().text),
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

fn choose_file(transaction: &mut Tx, title: &str, use_file: fn(&mut State, std::path::PathBuf)) {
    let options = FileDialogOptions {
        title: title.into(),
        ..FileDialogOptions::default()
    };
    transaction.open_file(options, move |state: &mut State, chosen, transaction| {
        transaction.instant();
        match chosen {
            Ok(Some(file)) => use_file(state, file),
            Ok(None) => {}
            Err(error) => state.report_problem("File dialog failed", &error),
        }
    });
}
