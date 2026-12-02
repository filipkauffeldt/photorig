use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, TextInput};

use super::dialog_header;
use super::resize_control::{ResizeControl, resize_control};
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

pub(super) fn export_dialog(state: &State) -> El {
    let (width, height) = size::EXPORT_DIALOG;
    col()
        .key("export-dialog")
        .size(width, height)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .px(space::XXL)
        .py(space::L)
        .gap(space::M)
        .child(dialog_header("Export", "close-export"))
        .child(labelled_row("Folder", folder_choice(state)))
        .child(labelled_row("Rename", rename_field(state)))
        .child(labelled_row("Resize", resize_field(state)))
        .child(export_row(state))
}

fn labelled_row(name: &'static str, control: El) -> El {
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::SETTINGS_LABEL)
                .child(text(name).font(type_::BODY).color(colors().muted)),
        )
        .child(control)
}

fn folder_choice(state: &State) -> El {
    let browse = Button::new("Browse")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_export_folder(transaction);
        })
        .build(kit())
        .key("export-browse");
    let (shown, ink) = match state.export_dialog.folder.as_deref() {
        Some(folder) => (cull_core::path::display_path(folder), colors().text),
        None => ("—".to_owned(), colors().dim),
    };
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(
            text(shown)
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::MONO)
                .color(ink),
        )
        .child(browse)
}

fn rename_field(state: &State) -> El {
    let input = TextInput::new(&state.export_dialog.rename)
        .label("Rename template")
        .placeholder("{filenamebase}")
        .width(None)
        .on_edit(|state: &mut State| &mut state.export_dialog.rename)
        .build(kit());
    el().key("export-rename").grow(1.0).min_w(0.0).child(input)
}

fn resize_field(state: &State) -> El {
    resize_control(ResizeControl {
        choice: &state.export_dialog.resize,
        edit: |state| &mut state.export_dialog.resize,
        toggle_key: "export-resize-toggle",
        field_key: "export-resize",
    })
}

fn export_row(state: &State) -> El {
    let export = Button::new("Export")
        .variant(ButtonVariant::Contrast)
        .disabled(state.export_dialog.folder.is_none())
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.run_export();
        })
        .build(kit())
        .key("export-run");
    row().w_full().child(spacer()).child(export)
}
