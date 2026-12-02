use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, NumberField, SegmentedControl, Select, TextInput,
};

use super::dialog_header;
use crate::settings::PairFile;
use crate::state::State;
use crate::theme::{colors, kit, size, space, type_};

const PAIR_FILES: [PairFile; 2] = [PairFile::Raw, PairFile::Jpeg];

pub(super) fn upload_dialog(state: &State, popups: &mut Vec<El>) -> El {
    let (width, height) = size::UPLOAD_DIALOG;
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
        .child(labelled_row(
            "Destination",
            destination_choice(state, popups),
        ))
        .child(labelled_row("Selection", selection_count(state)))
        .child(labelled_row("RAW + JPEG", pair_file_choice(state)))
        .child(labelled_row("Rename", rename_field(state)))
        .child(labelled_row("Resize", resize_field(state)))
        .child(send_row(state))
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

fn destination_choice(state: &State, popups: &mut Vec<El>) -> El {
    let names: Vec<String> = state
        .upload_presets
        .presets
        .iter()
        .map(|preset| preset.name.clone())
        .collect();
    let chosen = state
        .upload_dialog
        .destination
        .clone()
        .or_else(|| names.first().cloned());
    if names.is_empty() {
        let add = Button::new("Add destination")
            .variant(ButtonVariant::Neutral)
            .on_press_tx(|state: &mut State, transaction: &mut Tx| {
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
        .open(state.upload_dialog.destination_open)
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.upload_dialog.destination_open = !state.upload_dialog.destination_open;
        })
        .on_close_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.upload_dialog.destination_open = false;
        })
        .on_choose(|state: &mut State, name, transaction: &mut Tx| {
            transaction.instant();
            state.choose_upload_destination(name);
        })
        .build(kit(), popups);
    el().grow(1.0).min_w(0.0).child(select)
}

fn selection_count(state: &State) -> El {
    text(format!(
        "{} selected",
        super::marks::grouped_thousands(state.selection.len().max(1),)
    ))
    .font(type_::MONO)
    .color(colors().muted)
}

fn pair_file_choice(state: &State) -> El {
    let selected = PAIR_FILES
        .iter()
        .position(|&pair_file| pair_file == state.upload_dialog.pair_file);
    SegmentedControl::new(&["RAW", "JPEG"], selected)
        .label("File to send")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            if let Some(&pair_file) = PAIR_FILES.get(picked) {
                state.upload_dialog.pair_file = pair_file;
            }
        })
        .build(crate::theme::segmented_kit())
}

fn rename_field(state: &State) -> El {
    let input = TextInput::new(&state.upload_dialog.rename)
        .label("Rename template")
        .placeholder("{filenamebase}")
        .width(None)
        .on_edit(|state: &mut State| &mut state.upload_dialog.rename)
        .build(kit());
    el().key("upload-rename").grow(1.0).min_w(0.0).child(input)
}

fn resize_field(state: &State) -> El {
    let input = NumberField::new(&state.upload_dialog.resize)
        .label("Resize long edge")
        .placeholder("off")
        .integer()
        .max(10_000.0)
        .suffix("px")
        .width(None)
        .on_edit(|state: &mut State| &mut state.upload_dialog.resize)
        .build(kit());
    el().key("upload-resize").grow(1.0).min_w(0.0).child(input)
}

fn send_row(state: &State) -> El {
    let send = Button::new("Send")
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Regular)
        .disabled(state.upload_dialog.destination.is_none())
        .on_press_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.send_from_upload_dialog();
        })
        .build(kit())
        .key("upload-send");
    row().w_full().child(spacer()).child(send)
}
