use rune::{El, FileDialogOptions, TextEdit, Tx, col, row};
use rune_kit::{Button, ButtonVariant, SegmentedControl, TextInput};

use super::setting_row;
use crate::settings::PairFile;
use crate::state::State;
use crate::theme::{self, kit, space};
use crate::view::stops::{ringed, segment_stops, typing_stop};

const PAIR_FILES: [PairFile; 2] = [PairFile::Raw, PairFile::Jpeg];

pub(super) fn editor_settings(state: &State) -> El {
    col()
        .w_full()
        .gap(space::M)
        .child(setting_row("Application", application_field(state)))
        .child(setting_row("Arguments", arguments_field(state)))
        .child(setting_row("RAW + JPEG", pair_file_choice(state)))
}

fn application_field(state: &State) -> El {
    let input = TextInput::new(&state.settings_window.editor_command)
        .label("Application")
        .placeholder("System default")
        .width(None)
        .on_edit(|state: &mut State| &mut state.settings_window.editor_command)
        .on_change(|state: &mut State, _: &mut Tx| {
            let command = state.settings_window.editor_command.text.clone();
            state.set_editor_command(command);
        })
        .build(kit());
    let browse = Button::new("Browse")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|_: &mut State, transaction: &mut Tx| choose_application(transaction))
        .build(kit());
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(typing_stop("editor-command", input).grow(1.0).min_w(0.0))
        .child(ringed(browse).key("editor-browse"))
}

fn choose_application(transaction: &mut Tx) {
    let options = FileDialogOptions {
        title: "Editor".into(),
        ..FileDialogOptions::default()
    };
    transaction.open_file(options, |state: &mut State, chosen, transaction| {
        transaction.instant();
        match chosen {
            Ok(Some(path)) => {
                let command = path.display().to_string();
                state.settings_window.editor_command = TextEdit::new(&command);
                state.set_editor_command(command);
            }
            Ok(None) => {}
            Err(error) => state.report_problem("File dialog failed", &error),
        }
    });
}

fn arguments_field(state: &State) -> El {
    let input = TextInput::new(&state.settings_window.editor_arguments)
        .label("Arguments")
        .placeholder("{files}")
        .width(None)
        .on_edit(|state: &mut State| &mut state.settings_window.editor_arguments)
        .on_change(|state: &mut State, _: &mut Tx| {
            let arguments = state.settings_window.editor_arguments.text.clone();
            state.set_editor_arguments(arguments);
        })
        .build(kit());
    typing_stop("editor-arguments", input).grow(1.0).min_w(0.0)
}

fn pair_file_choice(state: &State) -> El {
    let selected = PAIR_FILES
        .iter()
        .position(|&send| send == state.settings.editor.send);
    let labels = ["RAW", "JPEG"];
    let control = SegmentedControl::new(&labels, selected)
        .label("File to send")
        .fit();
    segment_stops(control, "editor-pair-file", &labels, pick_pair_file)
        .build(theme::segmented_kit())
}

fn pick_pair_file(state: &mut State, picked: usize, transaction: &mut Tx) {
    transaction.instant();
    if let Some(&send) = PAIR_FILES.get(picked) {
        state.set_editor_pair_file(send);
    }
}
