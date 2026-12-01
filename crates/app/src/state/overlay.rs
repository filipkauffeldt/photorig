use cull_core::Action;
use rune::{Chord, KeyEvent, TextEdit, Tx};

use super::State;
use crate::chords::chord_from_event;
use crate::keys::Keys;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Overlay {
    #[default]
    None,
    Shortcuts,
    Settings,
    Ingest,
    QuitConfirmation,
    ConfirmDelete,
    Rename,
    ShiftTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Ingest,
    Metadata,
    Keyboard,
    Upload,
    Editor,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Capture {
    #[default]
    Idle,
    Recording(Action),
    Conflict {
        action: Action,
        chord: Chord,
        holder: Action,
    },
}

pub(crate) struct SettingsWindow {
    pub(crate) tab: SettingsTab,
    pub(crate) capture: Capture,
    pub(crate) action_search: TextEdit,
    pub(crate) editor_command: TextEdit,
    pub(crate) editor_arguments: TextEdit,
}

impl Default for SettingsWindow {
    fn default() -> Self {
        Self {
            tab: SettingsTab::General,
            capture: Capture::Idle,
            action_search: TextEdit::new(""),
            editor_command: TextEdit::new(""),
            editor_arguments: TextEdit::new(""),
        }
    }
}

impl State {
    pub(crate) fn open_settings(&mut self, tab: SettingsTab) {
        self.overlay = Overlay::Settings;
        self.reset_ingest_form();
        self.settings_window = SettingsWindow {
            tab,
            editor_command: TextEdit::new(&self.settings.editor.command),
            editor_arguments: TextEdit::new(&self.settings.editor.arguments),
            ..SettingsWindow::default()
        };
    }

    pub(crate) fn show_settings_tab(&mut self, tab: SettingsTab) {
        self.settings_window.tab = tab;
        self.settings_window.capture = Capture::Idle;
        self.reset_ingest_form();
    }

    pub(crate) fn close_overlay(&mut self) {
        self.overlay = Overlay::None;
        self.settings_window.capture = Capture::Idle;
    }

    pub(crate) fn is_recording_a_chord(&self) -> bool {
        self.overlay == Overlay::Settings
            && matches!(self.settings_window.capture, Capture::Recording(_))
    }

    pub(crate) fn start_recording(&mut self, action: Action) {
        self.settings_window.capture = Capture::Recording(action);
    }

    pub(crate) fn cancel_recording(&mut self) {
        self.settings_window.capture = Capture::Idle;
    }

    pub(crate) fn record_chord(&mut self, event: &KeyEvent, transaction: &Tx) {
        let Capture::Recording(action) = self.settings_window.capture else {
            return;
        };
        let Some(chord) = chord_from_event(event, transaction) else {
            return;
        };
        match self
            .keys
            .action_with(chord)
            .filter(|&holder| holder != action)
        {
            Some(holder) => {
                self.settings_window.capture = Capture::Conflict {
                    action,
                    chord,
                    holder,
                };
            }
            None => self.bind(action, chord),
        }
    }

    pub(crate) fn replace_conflicting_binding(&mut self) {
        if let Capture::Conflict { action, chord, .. } = self.settings_window.capture {
            self.bind(action, chord);
        }
    }

    pub(crate) fn reset_keymap(&mut self) {
        self.settings_window.capture = Capture::Idle;
        self.keys = Keys::new(None);
        self.save_keymap();
    }

    fn bind(&mut self, action: Action, chord: Chord) {
        self.settings_window.capture = Capture::Idle;
        self.keys = self.keys.rebound(action, chord);
        self.save_keymap();
    }

    fn save_keymap(&mut self) {
        if !self.keymap_problems.is_empty()
            && let Err(error) = self.config.back_up_keymap()
        {
            self.report_problem("Keymap not saved", &error);
            return;
        }
        self.keymap_problems.clear();
        if let Err(error) = self.config.save_keymap(&self.keys.user_toml()) {
            self.report_problem("Keymap not saved", &error);
        }
    }
}
