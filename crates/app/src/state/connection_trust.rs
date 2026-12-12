use photorig_transfer::{TransferError, known_hosts};

use super::{ConnectionTest, SettingsTab, State};
use crate::upload::connection_test::TrustAction;

impl State {
    pub(crate) fn trust_the_shown_identity(&mut self) {
        let ConnectionTest::Untrusted(prompt) = self.settings_window.upload.draft.test.clone()
        else {
            return;
        };
        let stored = match prompt.action {
            TrustAction::PinCertificate => {
                self.pin_certificate(prompt.identity.fingerprint);
                Ok(())
            }
            TrustAction::RememberHostKey { host, port, key } => {
                let store = self.config.known_hosts.as_deref();
                known_hosts::remember_presented_key(store, &host, port, &key)
            }
            TrustAction::ReplaceHostKey { host, port, key } => {
                let store = self.config.known_hosts.as_deref();
                known_hosts::trust_presented_key(store, &host, port, &key)
            }
        };
        match stored {
            Ok(()) | Err(TransferError::OtherHostKeyRemembered { .. }) => {
                self.test_preset_connection();
            }
            Err(error) => self.report_problem("Host key not trusted", &error),
        }
    }

    pub(crate) fn forget_pinned_certificate(&mut self) {
        let draft = &mut self.settings_window.upload.draft;
        draft.pinned_certificate = None;
        draft.test = ConnectionTest::Idle;
        self.save_pin_of_the_saved_preset();
    }

    pub(crate) fn review_untrusted_destination(&mut self, destination_name: &str) {
        let Some(position) = self
            .upload_presets
            .presets
            .iter()
            .position(|preset| preset.name == destination_name)
        else {
            return;
        };
        let upload = &self.settings_window.upload;
        let already_reviewing = upload.editing
            && upload.draft.original_name.as_deref() == Some(destination_name)
            && matches!(upload.draft.test, ConnectionTest::Untrusted(_));
        if already_reviewing {
            return;
        }
        self.open_settings(SettingsTab::Upload);
        self.start_editing_preset(position);
        self.test_preset_connection();
    }

    fn pin_certificate(&mut self, fingerprint: String) {
        let draft = &mut self.settings_window.upload.draft;
        draft.pinned_certificate = Some(fingerprint);
        draft.pinned_host = draft.host.text.trim().to_owned();
        self.save_pin_of_the_saved_preset();
    }

    fn save_pin_of_the_saved_preset(&mut self) {
        let draft = &self.settings_window.upload.draft;
        let Some(saved) = draft
            .original_name
            .as_deref()
            .and_then(|name| self.upload_presets.find(name))
            .filter(|saved| saved.host == draft.pinned_host || draft.pinned_certificate.is_none())
        else {
            return;
        };
        let repinned = photorig_transfer::DestinationPreset {
            pinned_certificate: draft.pinned_certificate.clone(),
            ..saved.clone()
        };
        self.upload_presets.upsert(repinned);
        if let Err(error) = self.config.save_upload_presets(&self.upload_presets) {
            self.report_problem("Upload presets not saved", &error);
        }
    }
}
