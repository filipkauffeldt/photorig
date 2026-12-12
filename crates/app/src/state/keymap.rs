use std::time::SystemTime;

use photorig_core::Action;
use rune::{Chord, Tx};

use super::State;
use super::overlay::Capture;
use crate::keys::Keys;

const SECONDS_BETWEEN_KEYMAP_CHECKS: f64 = 1.0;

#[derive(Debug, Default)]
pub(crate) struct KeymapFileWatch {
    modified_at: Option<SystemTime>,
    next_check_at: f64,
}

impl State {
    pub(crate) fn reset_keymap(&mut self) {
        self.settings_window.capture = Capture::Idle;
        self.keys = Keys::new(None);
        self.save_keymap();
    }

    pub(super) fn bind(&mut self, action: Action, chord: Chord) {
        self.settings_window.capture = Capture::Idle;
        self.keys = self.keys.rebound(action, chord);
        self.save_keymap();
    }

    pub(crate) fn open_keymap_file(&mut self, transaction: &mut Tx) {
        let path = match self.config.keymap_ready_to_edit() {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                self.report_problem("Cannot create keymap file", &error);
                return;
            }
        };
        self.note_the_keymap_file_as_seen();
        if let Err(error) = transaction.open_path(&path) {
            self.report_problem("Cannot open keymap file", &error);
        }
    }

    pub(crate) fn note_the_keymap_file_as_seen(&mut self) {
        self.keymap_file_watch.modified_at = self.config.keymap_modified_at();
    }

    pub(crate) fn reload_the_keymap_when_its_file_changed(&mut self, now: f64) -> bool {
        if now < self.keymap_file_watch.next_check_at {
            return false;
        }
        self.keymap_file_watch.next_check_at = now + SECONDS_BETWEEN_KEYMAP_CHECKS;
        let modified_at = self.config.keymap_modified_at();
        if modified_at == self.keymap_file_watch.modified_at {
            return false;
        }
        self.keymap_file_watch.modified_at = modified_at;
        self.keys = Keys::load(self.config.keymap.as_deref());
        self.keymap_problems = self.keys.problems.clone();
        self.show_notice("Reloaded keyboard shortcuts".into());
        true
    }

    fn save_keymap(&mut self) {
        if !self.keymap_problems.is_empty()
            && let Err(error) = self.config.back_up_keymap()
        {
            self.report_problem("Keymap not saved", &error);
            return;
        }
        self.keymap_problems.clear();
        let existing_toml = self.config.read_keymap();
        if let Err(error) = self
            .config
            .save_keymap(&self.keys.saved_toml(existing_toml.as_deref()))
        {
            self.report_problem("Keymap not saved", &error);
        }
        self.note_the_keymap_file_as_seen();
    }
}
