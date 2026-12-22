use std::time::{Duration, SystemTime};

use photorig_core::Action;
use rune::{Chord, Tx};

use super::State;
use super::overlay::Overlay;
use crate::keys::Keys;

const SECONDS_BETWEEN_KEYMAP_CHECKS: f64 = 1.0;

#[derive(Debug, Default)]
pub(crate) struct KeymapFileWatch {
    modified_at: Option<SystemTime>,
    next_check_at: f64,
    wake_is_pending: bool,
}

impl State {
    pub(crate) fn reset_keymap(&mut self) {
        self.cancel_recording();
        self.keys = Keys::new(None);
        self.save_keymap();
    }

    pub(super) fn bind(&mut self, action: Action, chord: Chord) {
        self.cancel_recording();
        self.keys = self.keys.rebound(action, chord);
        self.save_keymap();
    }

    pub(crate) fn open_keymap_file(&mut self, transaction: &mut Tx) {
        let path = match self.config.keymap_ready_to_edit() {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                self.notices
                    .report_problem("Cannot create keymap file", &error);
                return;
            }
        };
        self.note_the_keymap_file_as_seen();
        if let Err(error) = transaction.open_path(&path) {
            self.notices
                .report_problem("Cannot open keymap file", &error);
        }
    }

    pub(crate) fn note_the_keymap_file_as_seen(&mut self) {
        self.keymap_file_watch.modified_at = self.config.keymap_modified_at();
    }

    pub(crate) fn reload_the_keymap_while_settings_are_open(
        &mut self,
        now: f64,
        transaction: &mut Tx,
    ) -> bool {
        if !matches!(self.overlay.top, Overlay::Settings(_)) {
            self.keymap_file_watch.next_check_at = 0.0;
            return false;
        }
        if now < self.keymap_file_watch.next_check_at {
            self.keymap_file_watch.wake_for_the_next_keymap_check(
                self.keymap_file_watch.next_check_at - now,
                transaction,
            );
            return false;
        }
        self.keymap_file_watch.next_check_at = now + SECONDS_BETWEEN_KEYMAP_CHECKS;
        self.keymap_file_watch.wake_is_pending = false;
        self.keymap_file_watch
            .wake_for_the_next_keymap_check(SECONDS_BETWEEN_KEYMAP_CHECKS, transaction);
        self.reload_the_keymap_if_its_file_changed()
    }

    fn reload_the_keymap_if_its_file_changed(&mut self) -> bool {
        let modified_at = self.config.keymap_modified_at();
        if modified_at == self.keymap_file_watch.modified_at {
            return false;
        }
        self.keymap_file_watch.modified_at = modified_at;
        self.keys = Keys::load(self.config.keymap.as_deref());
        self.notices
            .replace_keymap_problems(self.keys.problems.clone());
        self.notices
            .show_notice("Reloaded keyboard shortcuts".into());
        true
    }

    fn save_keymap(&mut self) {
        if self.notices.has_keymap_problems()
            && let Err(error) = self.config.back_up_keymap()
        {
            self.notices.report_problem("Keymap not saved", &error);
            return;
        }
        self.notices.clear_keymap_problems();
        let existing_toml = self.config.read_keymap();
        if let Err(error) = self
            .config
            .save_keymap(&self.keys.saved_toml(existing_toml.as_deref()))
        {
            self.notices.report_problem("Keymap not saved", &error);
        }
        self.note_the_keymap_file_as_seen();
    }
}

impl KeymapFileWatch {
    fn wake_for_the_next_keymap_check(&mut self, wait: f64, transaction: &mut Tx) {
        if self.wake_is_pending {
            return;
        }
        self.wake_is_pending = true;
        transaction.wake_after(Duration::from_secs_f64(wait.max(0.0)));
    }
}
