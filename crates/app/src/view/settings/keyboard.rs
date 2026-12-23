use photorig_core::Action;
use rune::{Chord, El, ScrollSpec, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Keybind, TextInput};

use crate::action_names::{NAMED_ACTIONS, action_name};
use crate::keys::Keys;
use crate::state::{Capture, Notices, SettingsWindow, State};
use crate::theme::{colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;
use crate::view::stops::{ringed, typing_stop};

pub(super) fn keyboard_settings(keys: &Keys, notices: &Notices, window: &SettingsWindow) -> El {
    let rows = NAMED_ACTIONS
        .iter()
        .filter(|&&(action, name)| matches_search(keys, window, action, name))
        .map(|&(action, name)| binding_row(keys, window, action, name));
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::M)
        .child(toolbar(window))
        .children(keymap_notes(keys, notices))
        .child(overlay_scrolled(
            col()
                .key("bindings")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(rows),
        ))
}

fn matches_search(keys: &Keys, window: &SettingsWindow, action: Action, name: &str) -> bool {
    let wanted = window.action_search.text.to_lowercase();
    name.to_lowercase().contains(&wanted)
        || keys
            .chords_of(action)
            .any(|chord| chord.label().to_lowercase() == wanted)
}

fn toolbar(window: &SettingsWindow) -> El {
    let search = TextInput::new(&window.action_search)
        .label("Search actions")
        .placeholder("Search actions")
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state
                .overlay
                .settings_window_mut()
                .map(|window| &mut window.action_search)
        })
        .build(kit());
    let reset = Button::new("Reset to defaults")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.reset_keymap();
        })
        .build(kit());
    let edit_file = Button::new("Edit keymap.toml")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.open_keymap_file(transaction);
        })
        .build(kit());
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(typing_stop("action-search", search).grow(1.0))
        .child(edit_file.key("edit-keymap-file"))
        .child(reset.key("reset-keymap"))
}

fn keymap_notes(keys: &Keys, notices: &Notices) -> Option<El> {
    let problems = notices
        .keymap_problems()
        .iter()
        .map(|problem| format!("keymap.toml: {problem}"));
    let displaced = keys.displaced_defaults.iter().map(|displaced| {
        format!(
            "{} has no shortcut: {} is used by {}",
            action_name(displaced.action),
            displaced.chord.label(),
            action_name(displaced.holder)
        )
    });
    let lines: Vec<String> = problems.chain(displaced).collect();
    if lines.is_empty() {
        return None;
    }
    let notes = lines
        .into_iter()
        .map(|line| text(line).font(type_::SECONDARY).color(colors().muted));
    Some(
        col()
            .key("keymap-notes")
            .w_full()
            .gap(space::XS)
            .children(notes),
    )
}

fn binding_row(keys: &Keys, window: &SettingsWindow, action: Action, name: &'static str) -> El {
    let line = row()
        .key(format!("row-{action:?}"))
        .w_full()
        .h(size::SETTINGS_ROW)
        .pr(space::M)
        .gap(space::M)
        .center_y()
        .child(text(name).font(type_::BODY).color(colors().muted))
        .child(spacer());
    match window.capture {
        Capture::Conflict {
            action: wanting,
            chord,
            holder,
        } if wanting == action => line.children(conflict(chord, holder)),
        Capture::Recording(recording) if recording == action => line.child(recording_chip(action)),
        _ => line.child(binding_button(keys, action)),
    }
}

fn binding_button(keys: &Keys, action: Action) -> El {
    let chords: Vec<Chord> = keys.chords_of(action).collect();
    let chips = row().gap(space::XS).center_y();
    let chips = match chords.is_empty() {
        true => chips.child(text("—").font(type_::SECONDARY).color(colors().dim)),
        false => chips.children(chords.iter().map(keycap)),
    };
    ringed(chips)
        .key(format!("bind-{action:?}"))
        .px(space::S)
        .h(size::CHIP)
        .radius(size::CHIP_RADIUS)
        .role("button")
        .label(format!("Change {}", action_name(action)))
        .focusable(true)
        .keyboard_focus_only()
        .hover_fill(colors().raised)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.start_recording(action);
        })
}

fn keycap(chord: &Chord) -> El {
    Keybind::new(&[chord.label()]).keep_case().build(kit())
}

fn recording_chip(action: Action) -> El {
    ringed(row())
        .key(format!("recording-{action:?}"))
        .px(space::M)
        .h(size::CHIP)
        .radius(size::CHIP_RADIUS)
        .border(size::HAIRLINE, colors().text)
        .center_y()
        .child(
            text("Press keys")
                .font(type_::SECONDARY)
                .color(colors().text),
        )
        .focusable(true)
        .keyboard_focus_only()
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_recording();
        })
}

fn conflict(chord: Chord, holder: Action) -> [El; 4] {
    let replace = Button::new("Replace")
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Small)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.replace_conflicting_binding();
        })
        .build(kit())
        .key("replace-binding");
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_recording();
        })
        .build(kit())
        .key("cancel-binding");
    let holder_name = text(action_name(holder))
        .key("conflict")
        .font(type_::SECONDARY)
        .color(colors().text);
    [keycap(&chord), holder_name, replace, cancel]
}
