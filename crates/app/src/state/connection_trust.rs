use super::{ConnectionTest, PresetDraft, SettingsTab, SettingsWindow, State};
use crate::saved_state::UserSave;
use crate::upload::connection_test::TrustAction;

impl State {
    pub(crate) fn trust_the_shown_identity(&mut self) {
        let test = self.preset_draft().map(|draft| draft.test.clone());
        let Some(ConnectionTest::Untrusted(prompt)) = test else {
            return;
        };
        let save = match prompt.action {
            TrustAction::PinCertificate => {
                self.pin_certificate(prompt.identity.fingerprint);
                self.test_preset_connection();
                return;
            }
            TrustAction::RememberHostKey { host, port, key } => UserSave::HostKey {
                host,
                port,
                key,
                replaced_fingerprint: None,
            },
            TrustAction::ReplaceHostKey {
                host,
                port,
                key,
                replaced_fingerprint,
            } => UserSave::HostKey {
                host,
                port,
                key,
                replaced_fingerprint: Some(replaced_fingerprint),
            },
        };
        self.state_writer.save_for_the_user(save);
    }

    pub(crate) fn forget_pinned_certificate(&mut self) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.pinned_certificate = None;
            draft.test = ConnectionTest::Idle;
        }
        self.save_pin_of_the_saved_preset();
    }

    pub(crate) fn review_untrusted_destination(&mut self, destination_name: &str) {
        let Some(position) = self
            .uploads_ui
            .presets()
            .presets
            .iter()
            .position(|preset| preset.name == destination_name)
        else {
            return;
        };
        if self.is_already_reviewing(destination_name) {
            return;
        }
        self.open_settings(SettingsTab::Upload);
        self.start_editing_preset(position);
        self.test_preset_connection();
    }

    fn is_already_reviewing(&self, destination_name: &str) -> bool {
        let in_the_open_window = self.overlay.settings_window().is_some_and(|window| {
            reviewed_draft(window).is_some_and(|draft| {
                draft.original_name.as_deref() == Some(destination_name)
                    && matches!(draft.test, ConnectionTest::Untrusted(_))
            })
        });
        let in_a_closed_window = self
            .uploads_ui
            .remembers_an_untrusted_review_of(destination_name);
        in_the_open_window || in_a_closed_window
    }

    fn pin_certificate(&mut self, fingerprint: String) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.pinned_certificate = Some(fingerprint);
            draft.pinned_host = draft.host.text.trim().to_owned();
        }
        self.save_pin_of_the_saved_preset();
    }

    fn save_pin_of_the_saved_preset(&mut self) {
        let Some(draft) = self.preset_draft() else {
            return;
        };
        let Some(saved_name) = draft.original_name.clone() else {
            return;
        };
        let Some(saved) = self.uploads_ui.presets().find(&saved_name) else {
            return;
        };
        let certificate = draft.pinned_certificate.clone();
        if saved.host != draft.pinned_host && certificate.is_some() {
            return;
        }
        self.state_writer
            .save_for_the_user(UserSave::PinnedCertificate {
                id: saved.id.clone(),
                host: draft.pinned_host.clone(),
                certificate,
            });
    }
}

pub(super) fn reviewed_draft(window: &SettingsWindow) -> Option<&PresetDraft> {
    window.upload.editing.then_some(&window.upload.draft)
}
