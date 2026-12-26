use rune::{El, ScrollSpec, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Select};

use super::dialog_header;
use super::send_options::{
    group_title, if_exists_row, labelled_row, operations_rows, size_row, transmit_rows, videos_row,
};
use crate::send::Transmit;
use crate::state::{Browsing, DraftSlot, State, UploadDialog, UploadsUi};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

const SLOT: DraftSlot = DraftSlot::UploadDialog;

pub(super) fn upload_dialog(state: &State, dialog: &UploadDialog, popups: &mut Vec<El>) -> El {
    let (width, height) = size::UPLOAD_DIALOG;
    let options = col()
        .key("upload-options")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pr(size::HAIRLINE)
        .pb(space::M)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(space::XXS)
        .child(group_title("Destination"))
        .child(labelled_row(
            "Send to",
            destination_choice(&state.uploads_ui, dialog, popups),
        ))
        .child(if_exists_row(&dialog.options, SLOT))
        .child(group_title("Transmit"))
        .children(transmit_rows(&dialog.options, SLOT))
        .children(
            state
                .small_preview_line()
                .map(|line| size_row(line, "upload-size")),
        )
        // Watermarking and resizing come with saving as JPEG, which leaves videos out.
        .children(
            (dialog.options.transmit == Transmit::SavedAsJpeg
                && state
                    .photos
                    .holds_a_video_among(state.browsing.action_targets()))
            .then(|| videos_row("Sent unchanged", "upload-videos")),
        )
        .child(group_title("Operations"))
        .children(operations_rows(&dialog.options, SLOT));
    let above_footer = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(space::XXL)
        .gap(space::M)
        .child(dialog_header("Upload", "close-upload"))
        .child(overlay_scrolled(options));
    col()
        .key("upload-dialog")
        .size(width, height)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .py(space::L)
        .child(above_footer)
        .child(el().w_full().h(size::HAIRLINE).fill(colors().line))
        .child(send_row(&state.browsing, dialog))
}

fn destination_choice(uploads_ui: &UploadsUi, dialog: &UploadDialog, popups: &mut Vec<El>) -> El {
    let names: Vec<String> = uploads_ui
        .presets()
        .presets
        .iter()
        .map(|preset| preset.name.clone())
        .collect();
    let chosen = dialog
        .destination
        .clone()
        .or_else(|| names.first().cloned());
    if names.is_empty() {
        let add = Button::new("Add destination")
            .variant(ButtonVariant::Neutral)
            .on_press(|state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.close_overlay();
                state.open_settings(crate::state::SettingsTab::Upload);
            })
            .build(kit())
            .key("upload-add-destination");
        return row().grow(1.0).min_w(0.0).child(add);
    }
    let select = Select::new("upload-destination", &names)
        .appearance(rune_kit::SelectAppearance::Field)
        .fill()
        .current(chosen.as_deref())
        .placeholder("Destination")
        .label("Destination")
        .open(dialog.destination_open)
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.toggle_upload_destination_menu();
        })
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_upload_destination_menu();
        })
        .on_choose(|state: &mut State, name, transaction: &mut Tx| {
            transaction.instant();
            state.choose_upload_destination(name);
        })
        .build(kit(), popups);
    el().grow(1.0).min_w(0.0).child(select)
}

fn selection_count(browsing: &Browsing) -> El {
    text(format!(
        "{} selected",
        super::marks::grouped_thousands(browsing.selection().len().max(1),)
    ))
    .font(type_::BODY)
    .color(colors().muted)
}

fn send_row(browsing: &Browsing, dialog: &UploadDialog) -> El {
    let send = Button::new("Send")
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Regular)
        .disabled(dialog.destination.is_none())
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.send_from_upload_dialog();
        })
        .build(kit())
        .key("upload-send");
    row()
        .w_full()
        .px(space::XXL)
        .pt(space::M)
        .center_y()
        .child(selection_count(browsing))
        .child(spacer())
        .child(send)
}
