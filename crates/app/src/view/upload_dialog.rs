use rune::{El, ScrollSpec, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Select};

use super::dialog_header;
use super::send_options::{
    group_title, if_exists_row, labelled_row, operations_rows, transmit_rows,
};
use crate::send::Transmit;
use crate::state::{DraftSlot, State, UploadDialog};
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
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(space::XXS)
        .child(group_title("Destination"))
        .child(labelled_row(
            "Send to",
            destination_choice(state, dialog, popups),
        ))
        .child(labelled_row("Selection", selection_count(state)))
        .child(if_exists_row(&dialog.options, SLOT))
        .child(group_title("Transmit"))
        .children(transmit_rows(&dialog.options, SLOT))
        .children(videos_row(state, dialog))
        .child(group_title("Operations"))
        .children(operations_rows(&dialog.options, SLOT));
    col()
        .key("upload-dialog")
        .size(width, height)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .px(space::XXL)
        .py(space::L)
        .gap(space::M)
        .child(dialog_header("Upload", "close-upload"))
        .child(overlay_scrolled(options))
        .child(send_row(dialog))
}

fn destination_choice(state: &State, dialog: &UploadDialog, popups: &mut Vec<El>) -> El {
    let names: Vec<String> = state
        .uploads_ui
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

// Resizing and watermarking come with saving as JPEG, which leaves videos out.
fn videos_row(state: &State, dialog: &UploadDialog) -> Option<El> {
    let selects_a_video = (state.browsing.action_targets().into_iter())
        .any(|index| state.picture_sources().is_video(index));
    (dialog.options.transmit == Transmit::SavedAsJpeg && selects_a_video).then(|| {
        labelled_row(
            "Videos",
            text("Sent unchanged")
                .key("upload-videos")
                .font(type_::BODY)
                .color(colors().muted),
        )
    })
}

fn selection_count(state: &State) -> El {
    text(format!(
        "{} selected",
        super::marks::grouped_thousands(state.browsing.selection().len().max(1),)
    ))
    .font(type_::MONO)
    .color(colors().muted)
}

fn send_row(dialog: &UploadDialog) -> El {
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
    row().w_full().child(spacer()).child(send)
}
