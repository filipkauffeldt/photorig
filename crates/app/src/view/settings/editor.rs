use rune::{El, FileDialogOptions, Tx, col, row};
use rune_kit::{Button, ButtonVariant, SegmentedControl, TextInput};

use super::setting_row;
use crate::settings::{PairFile, Settings};
use crate::state::{SettingsWindow, State};
use crate::theme::{self, kit, space};
use crate::view::stops::{segment_stops, typing_stop};

const PAIR_FILES: [PairFile; 2] = [PairFile::Raw, PairFile::Jpeg];

pub(super) fn editor_settings(settings: &Settings, window: &SettingsWindow) -> El {
    col()
        .w_full()
        .gap(space::M)
        .child(setting_row("Application", application_field(window)))
        .child(setting_row("Arguments", arguments_field(window)))
        .child(setting_row("RAW + JPEG", pair_file_choice(settings)))
}

fn application_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.editor_command)
        .label("Application")
        .placeholder("System default")
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state
                .overlay
                .settings_window_mut()
                .map(|window| &mut window.editor_command)
        })
        .on_change(|state: &mut State, _: &mut Tx| {
            if let Some(command) = state.typed_editor_command() {
                state.set_editor_command(command);
            }
        })
        .build(kit());
    let browse = Button::new("Browse")
        .variant(ButtonVariant::Neutral)
        .on_press(|_: &mut State, transaction: &mut Tx| choose_application(transaction))
        .build(kit());
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(typing_stop("editor-command", input).grow(1.0).min_w(0.0))
        .child(browse.key("editor-browse"))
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
                state.show_the_editor_command(&command);
                state.set_editor_command(command);
            }
            Ok(None) => {}
            Err(error) => state.notices.report_problem("File dialog failed", &error),
        }
    });
}

fn arguments_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.editor_arguments)
        .label("Arguments")
        .placeholder("{files}")
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state
                .overlay
                .settings_window_mut()
                .map(|window| &mut window.editor_arguments)
        })
        .on_change(|state: &mut State, _: &mut Tx| {
            if let Some(arguments) = state.typed_editor_arguments() {
                state.set_editor_arguments(arguments);
            }
        })
        .build(kit());
    typing_stop("editor-arguments", input).grow(1.0).min_w(0.0)
}

fn pair_file_choice(settings: &Settings) -> El {
    let selected = PAIR_FILES
        .iter()
        .position(|&send| send == settings.editor.send);
    let labels = ["RAW", "JPEG"];
    let control = SegmentedControl::new(&labels, selected)
        .label("File to send")
        .fit();
    segment_stops(control, "editor-pair-file", labels.len(), pick_pair_file)
        .build(theme::segmented_kit())
}

fn pick_pair_file(state: &mut State, picked: usize, transaction: &mut Tx) {
    transaction.instant();
    if let Some(&send) = PAIR_FILES.get(picked) {
        state.set_editor_pair_file(send);
    }
}
