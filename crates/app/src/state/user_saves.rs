use photorig_state::StateError;
use photorig_transfer::{DestinationPreset, TransferError, keychain};

use super::State;
use crate::saved_state::{SaveError, UserSave};
use crate::send::SendOptions;

const DESTINATIONS_NOT_SAVED: &str = "Upload destinations not saved";

impl State {
    pub(super) fn show_what_was_saved(&mut self, save: UserSave) {
        match save {
            UserSave::Destination {
                preset, options, ..
            } => self.show_the_saved_destination(preset, options),
            UserSave::RemovedDestination(preset) => self.forget_the_removed_destination(&preset),
            UserSave::PinnedCertificate {
                id, certificate, ..
            } => self.uploads_ui.pin_certificate(&id, certificate),
            UserSave::HostKey { .. } => self.test_preset_connection(),
        }
    }

    pub(super) fn show_what_was_not_saved(&mut self, save: &UserSave, failure: &SaveError) {
        match save {
            // Another program stored a key first: the test shows it beside the server's.
            UserSave::HostKey { .. } if is_another_key_stored(failure) => {
                self.test_preset_connection();
            }
            UserSave::HostKey { .. } => {
                self.notices.report_problem("Host key not trusted", failure);
            }
            UserSave::Destination { .. } => {
                self.uploads
                    .follow_the_destinations(&self.uploads_ui.presets().presets);
                self.notices.report_problem(DESTINATIONS_NOT_SAVED, failure);
            }
            UserSave::RemovedDestination(_) | UserSave::PinnedCertificate { .. } => {
                self.notices.report_problem(DESTINATIONS_NOT_SAVED, failure);
            }
        }
    }

    fn show_the_saved_destination(&mut self, preset: DestinationPreset, options: SendOptions) {
        let is_still_being_edited = self
            .preset_draft()
            .is_some_and(|draft| draft.id == preset.id);
        self.uploads_ui.save_preset(preset, options);
        self.uploads
            .follow_the_destinations(&self.uploads_ui.presets().presets);
        if is_still_being_edited {
            self.cancel_preset_draft();
        }
    }

    fn forget_the_removed_destination(&mut self, preset: &DestinationPreset) {
        self.uploads_ui.remove_preset(&preset.id);
        if let Err(error) = keychain::delete_password(preset.keychain_account()) {
            self.notices.report_problem("Password not removed", &error);
        }
        if let Err(error) = keychain::delete_passphrase(preset.keychain_account()) {
            self.notices
                .report_problem("Passphrase not removed", &error);
        }
    }
}

fn is_another_key_stored(failure: &SaveError) -> bool {
    matches!(
        failure,
        SaveError::Database(StateError::Transfer(
            TransferError::OtherHostKeyRemembered { .. }
        ))
    )
}
