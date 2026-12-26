use photorig_core::Action;
use rune::{Key, KeyEvent, Modifier, Mods, Tx};

use crate::keys::belongs_to_a_text_field;
use crate::state::{CodeStep, CursorMove, Overlay, State, SwitcherStep, UnsavedAnswer};
use crate::stop_geometry::Arrow;
use crate::view::{CROP_ANGLE, CROP_ANGLE_FIELD, CROP_BAR, CROP_RATIO};

pub(crate) fn dispatch_key(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    let handled = route_key(state, event, transaction);
    state.check_invariants();
    handled
}

fn route_key(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if state.menus.field_menu().is_some() {
        return false;
    }
    if state.menus.photo_menu().is_some() && moves_in_or_picks_from_a_menu(event) {
        return false;
    }
    if state.shown_problem_details().is_some() {
        return dispatch_to_problem_details(state, event, transaction);
    }
    let handled = match &state.overlay.top {
        Overlay::Settings(_) => dispatch_to_settings(state, event, transaction),
        Overlay::Shortcuts => dispatch_to_shortcut_list(state, event, transaction),
        Overlay::Ingest => dispatch_to_ingest_sheet(state, event, transaction),
        Overlay::QuitConfirmation
        | Overlay::UpdateQuestion
        | Overlay::ReleaseNotes
        | Overlay::CopyFields
        | Overlay::Filters
        | Overlay::BatchJobs
        | Overlay::TemplatePicker => dispatch_to_small_dialog(state, event),
        Overlay::TemplateEditor(_) => dispatch_to_template_editor(state, event, transaction),
        Overlay::ConfirmDelete => dispatch_to_delete_confirmation(state, event, transaction),
        Overlay::ConfirmCloseAll => dispatch_to_close_all_confirmation(state, event, transaction),
        Overlay::ConfirmDiscard(_) => dispatch_to_discard_confirmation(state, event),
        Overlay::Rename(_) => dispatch_to_rename(state, event, transaction),
        Overlay::ShiftTime(_) => dispatch_to_shift_time(state, event, transaction),
        Overlay::FindReplace(_) => dispatch_to_find_replace(state, event, transaction),
        Overlay::CodeViewer(_) => dispatch_to_code_viewer(state, event, transaction),
        Overlay::UploadDialog(_) | Overlay::Export(_) => {
            dispatch_to_upload_overlay(state, event, transaction)
        }
        Overlay::FolderSwitcher => dispatch_to_folder_switcher(state, event, transaction),
        Overlay::None => dispatch_to_library_or_text_field(state, event, transaction),
    };
    if handled {
        transaction.instant();
    }
    handled
}

pub(crate) fn dispatch_modifier_key(
    state: &mut State,
    event: &KeyEvent,
    transaction: &mut Tx,
) -> bool {
    let switches =
        matches!(state.overlay.top, Overlay::FolderSwitcher) && lets_go_of_a_chord_modifier(event);
    if switches {
        transaction.instant();
        state.switch_to_selected_folder(transaction);
    }
    state.check_invariants();
    switches
}

fn lets_go_of_a_chord_modifier(event: &KeyEvent) -> bool {
    let Key::Modifier {
        modifier,
        pressed: false,
    } = event.key
    else {
        return false;
    };
    match modifier {
        Modifier::ControlLeft | Modifier::ControlRight => !event.mods.ctrl,
        Modifier::AltLeft | Modifier::AltRight => !event.mods.alt,
        Modifier::SuperLeft | Modifier::SuperRight => !event.mods.logo,
        _ => false,
    }
}

fn moves_in_or_picks_from_a_menu(event: &KeyEvent) -> bool {
    let navigates = match &event.key {
        Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End => true,
        Key::Enter | Key::Tab => true,
        Key::Text(text) => text == " ",
        _ => false,
    };
    navigates && event.mods == Mods::default()
}

fn dispatch_to_problem_details(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    let closes = event.key == Key::Escape;
    if closes {
        state.notices.close_problem_details();
        transaction.instant();
    }
    closes
}

fn dispatch_to_folder_switcher(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    match state.keys.action(event, transaction) {
        Some(Action::SwitchFolder) => state
            .folder_list
            .step_through_the_switcher(SwitcherStep::Forward),
        Some(Action::SwitchFolderBack) => state
            .folder_list
            .step_through_the_switcher(SwitcherStep::Backward),
        Some(Action::CloseFolder) => state.remove_selected_switcher_card(),
        _ if event.key == Key::Escape => state.close_overlay(),
        _ if event.key == Key::Enter => state.switch_to_selected_folder(transaction),
        _ if event.key == Key::Delete => state.remove_selected_switcher_card(),
        _ if event.key == Key::Tab && event.mods.shift => {
            state
                .folder_list
                .step_through_the_switcher(SwitcherStep::Backward);
        }
        _ if event.key == Key::Tab => state
            .folder_list
            .step_through_the_switcher(SwitcherStep::Forward),
        _ => {}
    }
    true
}

fn dispatch_to_library_or_text_field(
    state: &mut State,
    event: &KeyEvent,
    transaction: &mut Tx,
) -> bool {
    match transaction.text_focused() {
        true => dispatch_past_text_field(state, event, transaction),
        false => dispatch_to_library(state, event, transaction),
    }
}

fn dispatch_to_library(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if let Some(handled) = dispatch_to_crop_tool(state, event, transaction) {
        return handled;
    }
    let handled = match state.keys.action(event, transaction) {
        Some(action) => state.apply(action, transaction),
        None => extend_selection(state, event, transaction),
    };
    handled || leave_full_screen_on_escape(state, event, transaction)
}

fn dispatch_to_crop_tool(
    state: &mut State,
    event: &KeyEvent,
    transaction: &mut Tx,
) -> Option<bool> {
    if !state.cropping.is_active() {
        return None;
    }
    debug_assert!(state.cropping.tool().is_none() || state.crop_tool().is_some());
    let plain = event.mods == Mods::default();
    let only_shift_held = event.mods
        == Mods {
            shift: event.mods.shift,
            ..Mods::default()
        };
    let moves_the_angle = matches!(
        event.key,
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
    );
    if moves_the_angle && transaction.focus_within(CROP_ANGLE) {
        return Some(false);
    }
    match event.key {
        Key::Escape if plain => drop(state.cropping.close()),
        // Enter presses a focused button of the tool's bar.
        Key::Enter if plain && !transaction.focus_within(CROP_BAR) => state.keep_open_crop(),
        _ => {
            let arrow = nudging_arrow(&event.key).filter(|_| only_shift_held)?;
            if let Some(tool) = state.cropping.tool_mut() {
                tool.nudge(arrow, event.mods.shift);
            }
        }
    }
    Some(true)
}

fn nudging_arrow(key: &Key) -> Option<Arrow> {
    match key {
        Key::Left => Some(Arrow::Left),
        Key::Right => Some(Arrow::Right),
        Key::Up => Some(Arrow::Up),
        Key::Down => Some(Arrow::Down),
        _ => None,
    }
}

fn leave_full_screen_on_escape(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    event.key == Key::Escape
        && event.mods == Mods::default()
        && state.leave_full_screen(transaction)
}

fn extend_selection(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if !event.mods.shift || state.browsing.is_compare() {
        return false;
    }
    let without_shift = KeyEvent {
        key: event.key.clone(),
        mods: Mods {
            shift: false,
            ..event.mods
        },
    };
    let Some((action, target)) = state
        .keys
        .action(&without_shift, transaction)
        .and_then(|action| Some((action, state.navigation_target(action)?)))
    else {
        return false;
    };
    state.go_to(action, target, CursorMove::Extend, transaction);
    true
}

fn dispatch_past_text_field(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if event.key == Key::Escape && transaction.focus_within(CROP_RATIO) {
        if let Some(tool) = state.cropping.tool_mut() {
            tool.stop_typing_a_ratio();
        }
        transaction.blur();
        return true;
    }
    if event.key == Key::Escape && transaction.focus_within(CROP_ANGLE_FIELD) {
        transaction.blur();
        return true;
    }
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

fn dispatch_to_template_editor(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    let Overlay::TemplateEditor(editor) = &state.overlay.top else {
        return false;
    };
    if event.key != Key::Escape || editor.open_mode_menu.is_some() {
        return false;
    }
    match (editor.asking.is_some(), transaction.text_focused()) {
        (true, _) => state.answer_unsaved_prompt(UnsavedAnswer::Cancel, transaction),
        (false, true) => transaction.blur(),
        (false, false) => state.close_template_editor_asking_about_changes(transaction),
    }
    true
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

fn dispatch_to_close_all_confirmation(
    state: &mut State,
    event: &KeyEvent,
    transaction: &mut Tx,
) -> bool {
    match event.key {
        Key::Escape => state.close_overlay(),
        Key::Enter if event.mods == Mods::default() => {
            transaction.blur();
            state.close_all_folders(transaction);
        }
        _ => return false,
    }
    true
}

fn dispatch_to_discard_confirmation(state: &mut State, event: &KeyEvent) -> bool {
    let cancels =
        event.key == Key::Escape || (event.key == Key::Enter && event.mods == Mods::default());
    if cancels {
        state.close_overlay();
    }
    cancels
}

fn dispatch_to_rename(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    match event.key {
        Key::Escape => close_overlay_or_leave_field(state, transaction),
        Key::Enter if event.mods == Mods::default() => {
            transaction.blur();
            state.apply_rename();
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

fn dispatch_to_find_replace(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    match event.key {
        Key::Escape => {
            transaction.blur();
            state.close_overlay();
        }
        Key::Enter
            if event.mods == Mods::default() && enter_belongs_to_the_find_dialog(transaction) =>
        {
            state.find_next_match(transaction);
        }
        _ => return dispatch_to_library_or_text_field(state, event, transaction),
    }
    true
}

fn enter_belongs_to_the_find_dialog(transaction: &Tx) -> bool {
    !transaction.text_focused() || transaction.focus_within(crate::view::FIND_SHEET)
}

fn dispatch_to_code_viewer(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    let plain = event.mods == Mods::default();
    match event.key {
        Key::Escape => state.close_overlay(),
        Key::Enter if plain => state.paste_selected_code_cell(transaction),
        Key::Up if plain => state.move_code_selection(CodeStep::Up, transaction),
        Key::Down if plain => state.move_code_selection(CodeStep::Down, transaction),
        Key::Left if plain => state.move_code_selection(CodeStep::Left, transaction),
        Key::Right if plain => state.move_code_selection(CodeStep::Right, transaction),
        _ if state.keys.action(event, transaction) == Some(Action::ShowCodeReplacements) => {
            state.close_overlay();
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
    if matches!(&state.overlay.top, Overlay::Settings(window) if window.has_an_open_menu()) {
        return false;
    }
    if transaction.text_focused() {
        return dispatch_while_typing_in_settings(state, event, transaction);
    }
    if let Some(arrow) = plain_arrow(event) {
        if state.slider_takes_the_arrow(arrow, transaction) {
            return false;
        }
        state.move_the_settings_keys(arrow, transaction);
        return true;
    }
    if presses_the_focused_control(event) {
        state.keep_the_settings_keys_through_a_press(transaction);
        return false;
    }
    if event.key == Key::Escape {
        state.close_overlay();
        return true;
    }
    close_settings_on_its_own_shortcut(state, event, transaction)
}

fn dispatch_while_typing_in_settings(
    state: &mut State,
    event: &KeyEvent,
    transaction: &mut Tx,
) -> bool {
    let leaves_the_field = event.key == Key::Escape || is_plain_enter(event);
    if leaves_the_field && state.stop_typing_in_settings(transaction) {
        return true;
    }
    if event.key == Key::Escape {
        transaction.blur();
        return true;
    }
    close_settings_on_its_own_shortcut(state, event, transaction)
}

fn close_settings_on_its_own_shortcut(
    state: &mut State,
    event: &KeyEvent,
    transaction: &mut Tx,
) -> bool {
    let reopens = state.keys.action(event, transaction) == Some(Action::OpenSettings);
    if reopens {
        state.close_overlay();
    }
    reopens
}

fn plain_arrow(event: &KeyEvent) -> Option<Arrow> {
    if event.mods != Mods::default() {
        return None;
    }
    match event.key {
        Key::Up => Some(Arrow::Up),
        Key::Down => Some(Arrow::Down),
        Key::Left => Some(Arrow::Left),
        Key::Right => Some(Arrow::Right),
        _ => None,
    }
}

fn presses_the_focused_control(event: &KeyEvent) -> bool {
    let is_space = matches!(&event.key, Key::Text(typed) if typed == " ");
    event.mods == Mods::default() && (is_space || event.key == Key::Enter)
}

fn is_plain_enter(event: &KeyEvent) -> bool {
    event.key == Key::Enter && event.mods == Mods::default()
}

fn dispatch_to_upload_overlay(state: &mut State, event: &KeyEvent, transaction: &mut Tx) -> bool {
    if event.key != Key::Escape {
        return false;
    }
    let destination_menu_open =
        matches!(&state.overlay.top, Overlay::UploadDialog(dialog) if dialog.destination_open);
    if destination_menu_open {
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
