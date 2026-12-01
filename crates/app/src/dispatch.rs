use cull_core::Action;
use rune::{Key, KeyEvent, Mods, Tx};

use crate::keys::belongs_to_a_text_field;
use crate::state::{Overlay, State, ViewMode};

pub(crate) fn dispatch_key(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    let handled = match state.overlay {
        Overlay::Settings => dispatch_to_settings(state, event, transaction),
        Overlay::Shortcuts => dispatch_to_shortcut_list(state, event, transaction),
        Overlay::Ingest => dispatch_to_ingest_sheet(state, event, transaction),
        Overlay::QuitConfirmation | Overlay::CopyFields | Overlay::TemplatePicker => {
            dispatch_to_small_dialog(state, event)
        }
        Overlay::ConfirmDelete => dispatch_to_delete_confirmation(state, event, transaction),
        Overlay::Rename => dispatch_to_rename(state, event, transaction),
        Overlay::ShiftTime => dispatch_to_shift_time(state, event, transaction),
        Overlay::UploadDialog | Overlay::Export => {
            dispatch_to_upload_overlay(state, event, transaction)
        }
        Overlay::None if transaction.text_focused() => {
            dispatch_past_text_field(state, event, transaction)
        }
        Overlay::None => dispatch_to_library(state, event, transaction),
    };
    if handled {
        transaction.instant();
    }
    handled
}

fn dispatch_to_library(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    match state.keys.action(event, transaction) {
        Some(action) => state.apply(action, transaction),
        None => extend_selection(state, event, transaction),
    }
}

fn extend_selection(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if !event.mods.shift || state.view_mode == ViewMode::Compare {
        return false;
    }
    let without_shift = KeyEvent {
        key: event.key.clone(),
        mods: Mods {
            shift: false,
            ..event.mods
        },
    };
    let Some(target) = state
        .keys
        .action(&without_shift, transaction)
        .and_then(|action| state.navigation_target(action))
    else {
        return false;
    };
    state.extend_cursor(target, transaction);
    true
}

fn dispatch_past_text_field(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if event.key == Key::Escape && transaction.focus_within("search") {
        state.close_search(transaction);
        return true;
    }
    match state.keys.action(event, transaction) {
        Some(action) if !belongs_to_a_text_field(event, action) => state.apply(action, transaction),
        _ => false,
    }
}

fn dispatch_to_shortcut_list(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    match state.keys.action(event, transaction) {
        Some(Action::ShowShortcuts) => state.close_overlay(),
        Some(action @ (Action::OpenSettings | Action::OpenKeymapEditor)) => {
            state.apply(action, transaction);
        }
        _ if event.key == Key::Escape => state.close_overlay(),
        _ => {}
    }
    true
}

fn dispatch_to_small_dialog(state: &mut State, event: &KeyEvent) -> bool {
    let keeps_running = event.key == Key::Escape;
    if keeps_running {
        state.close_overlay();
    }
    keeps_running
}

fn dispatch_to_ingest_sheet(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if event.key == Key::Escape {
        close_overlay_or_leave_field(state, transaction);
        return true;
    }
    if event.key == Key::Enter && event.mods == Mods::default() && !transaction.text_focused() {
        state.start_ingest(transaction);
        return true;
    }
    match state.keys.action(event, transaction) {
        Some(Action::Ingest) => state.close_overlay(),
        Some(Action::OpenSettings) => {
            state.apply(Action::OpenSettings, transaction);
        }
        _ => return false,
    }
    true
}

fn dispatch_to_delete_confirmation(
    state: &mut State,
    event: &KeyEvent,
    transaction: &mut Tx,
) -> bool {
    match event.key {
        Key::Escape => state.close_overlay(),
        Key::Enter if event.mods == Mods::default() => {
            transaction.blur();
            state.confirm_delete(transaction);
        }
        _ => return false,
    }
    true
}

fn dispatch_to_rename(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    match event.key {
        Key::Escape => close_overlay_or_leave_field(state, transaction),
        Key::Enter if event.mods == Mods::default() => {
            transaction.blur();
            state.apply_rename(transaction);
        }
        _ => return false,
    }
    true
}

fn dispatch_to_shift_time(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    match event.key {
        Key::Escape => close_overlay_or_leave_field(state, transaction),
        Key::Enter if event.mods == Mods::default() => {
            transaction.blur();
            state.apply_shift_capture_time(transaction);
        }
        _ => return false,
    }
    true
}

fn dispatch_to_settings(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if state.is_recording_a_chord() {
        record_or_cancel(state, event, transaction);
        return true;
    }
    if event.key == Key::Escape {
        close_overlay_or_leave_field(state, transaction);
        return true;
    }
    let reopens = state.keys.action(event, transaction) == Some(Action::OpenSettings);
    if reopens {
        state.close_overlay();
    }
    reopens
}

fn dispatch_to_upload_overlay(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if event.key != Key::Escape {
        return false;
    }
    if state.overlay == Overlay::UploadDialog && state.upload_dialog.destination_open {
        return false;
    }
    match transaction.text_focused() {
        true => transaction.blur(),
        false => state.close_overlay(),
    }
    true
}

fn record_or_cancel(state: &mut State, event: &KeyEvent, transaction: &mut Tx) {
    let cancels = event.key == Key::Escape && event.mods == Mods::default();
    match cancels {
        true => state.cancel_recording(),
        false => state.record_chord(event, transaction),
    }
}

fn close_overlay_or_leave_field(state: &mut State, transaction: &mut Tx) {
    match transaction.text_focused() {
        true => transaction.blur(),
        false => state.close_overlay(),
    }
}
