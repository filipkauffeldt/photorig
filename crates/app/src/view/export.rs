use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Switch, TextInput};

use super::dialog_header;
use super::resize_control::{ResizeControl, ResizeTarget, resize_control};
use super::send_options::{labelled_row, size_row, videos_row};
use super::stops::switch_stop;
use crate::state::{ExportDialog, State};
use crate::theme::{colors, kit, size, space, type_};
use crate::view_text::grouped_thousands;

pub(super) fn export_dialog(
    dialog: &ExportDialog,
    selects_a_video: bool,
    cropped_count: usize,
    size_line: Option<String>,
) -> El {
    let (width, height) = size::EXPORT_DIALOG;
    let renders_a_photo = dialog.resize.enabled || cropped_count > 0;
    col()
        .key("export-dialog")
        .w(width)
        .min_h(height)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .px(space::XXL)
        .py(space::L)
        .gap(space::M)
        .child(dialog_header("Export", "close-export"))
        .child(labelled_row("Folder", folder_choice(dialog)))
        .child(labelled_row("Rename", rename_field(dialog)))
        .child(labelled_row("Resize", resize_field(dialog)))
        .children(size_line.map(|line| size_row(line, "export-size")))
        .child(labelled_row("Apply crop", crop_switch(dialog)))
        .children((cropped_count > 0).then(|| cropped_row(cropped_count)))
        .children(renders_a_photo.then(|| labelled_row("Convert to sRGB", srgb_switch(dialog))))
        .children(
            (renders_a_photo && selects_a_video)
                .then(|| videos_row("Copied unchanged", "export-videos")),
        )
        .child(export_row(dialog))
}

fn folder_choice(dialog: &ExportDialog) -> El {
    let browse = Button::new("Browse")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_export_folder(transaction);
        })
        .build(kit())
        .key("export-browse");
    let (shown, ink) = match dialog.folder.as_deref() {
        Some(folder) => (photorig_core::path::display_path(folder), colors().text),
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

fn rename_field(dialog: &ExportDialog) -> El {
    let input = TextInput::new(&dialog.rename)
        .label("Rename template")
        .placeholder("{filenamebase}")
        .width(None)
        .on_edit_opt(|state: &mut State| state.export_rename_mut())
        .build(kit());
    el().key("export-rename").grow(1.0).min_w(0.0).child(input)
}

fn resize_field(dialog: &ExportDialog) -> El {
    resize_control(ResizeControl {
        choice: &dialog.resize,
        edit: ResizeTarget::Export,
        toggle_key: "export-resize-toggle",
        field_key: "export-resize",
    })
}

fn crop_switch(dialog: &ExportDialog) -> El {
    let switch = Switch::new(dialog.apply_crop)
        .label("Apply crop")
        .hide_label();
    switch_stop(
        "export-crop",
        switch,
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_export_crop();
        },
    )
}

fn cropped_row(count: usize) -> El {
    let line = match count {
        1 => "1 cropped photo will be saved as a JPEG".to_owned(),
        _ => format!(
            "{} cropped photos will be saved as JPEGs",
            grouped_thousands(count)
        ),
    };
    let line = text(line)
        .key("export-cropped")
        .grow(1.0)
        .min_w(0.0)
        .wrap()
        .font(type_::BODY)
        .color(colors().muted);
    labelled_row("", line)
}

fn srgb_switch(dialog: &ExportDialog) -> El {
    let switch = Switch::new(dialog.convert_to_srgb)
        .label("Convert to sRGB")
        .hide_label();
    switch_stop(
        "export-srgb",
        switch,
        |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_export_srgb();
        },
    )
}

fn export_row(dialog: &ExportDialog) -> El {
    let export = Button::new("Export")
        .variant(ButtonVariant::Contrast)
        .disabled(dialog.folder.is_none())
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.run_export();
        })
        .build(kit())
        .key("export-run");
    row().w_full().child(spacer()).child(export)
}
