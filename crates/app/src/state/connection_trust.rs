use photorig_transfer::{TransferError, known_hosts};

use super::{ConnectionTest, PresetDraft, SettingsTab, SettingsWindow, State};
use crate::upload::connection_test::{TestOutcome, TrustAction};

pub(crate) struct ClosedTrustReview {
    destination: String,
    tested_as: String,
    untrusted: bool,
}

impl State {
    pub(crate) fn trust_the_shown_identity(&mut self) {
        let test = self.preset_draft().map(|draft| draft.test.clone());
        let Some(ConnectionTest::Untrusted(prompt)) = test else {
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
        if let Some(draft) = self.preset_draft_mut() {
            draft.pinned_certificate = None;
            draft.test = ConnectionTest::Idle;
        }
        self.save_pin_of_the_saved_preset();
    }

    pub(crate) fn review_untrusted_destination(&mut self, destination_name: &str) {
        let Some(position) = self
            .uploads_ui
            .upload_presets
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
        let in_the_open_window = self.settings_window().is_some_and(|window| {
            reviewed_draft(window).is_some_and(|draft| {
                draft.original_name.as_deref() == Some(destination_name)
                    && matches!(draft.test, ConnectionTest::Untrusted(_))
            })
        });
        let in_a_closed_window = self
            .uploads_ui
            .closed_trust_review
            .as_ref()
            .is_some_and(|review| review.destination == destination_name && review.untrusted);
        in_the_open_window || in_a_closed_window
    }

    pub(super) fn remember_a_closed_trust_review(&mut self, window: &SettingsWindow) {
        let Some(draft) = reviewed_draft(window) else {
            return;
        };
        let untrusted = matches!(draft.test, ConnectionTest::Untrusted(_));
        let still_testing = draft.test == ConnectionTest::Running;
        let Some(destination) = draft.original_name.clone() else {
            return;
        };
        if untrusted || still_testing {
            self.uploads_ui.closed_trust_review = Some(ClosedTrustReview {
                destination,
                tested_as: draft.name.text.trim().to_owned(),
                untrusted,
            });
        }
    }

    pub(super) fn note_the_test_of_a_closed_review(
        &mut self,
        preset_name: &str,
        outcome: &TestOutcome,
    ) {
        if let Some(review) = &mut self.uploads_ui.closed_trust_review
            && review.tested_as == preset_name
        {
            review.untrusted = matches!(outcome, TestOutcome::Untrusted(_));
        }
    }

    pub(super) fn remembers_a_closed_trust_review(&self) -> bool {
        self.uploads_ui.closed_trust_review.is_some()
    }

    pub(super) fn forget_the_closed_trust_review(&mut self) {
        self.uploads_ui.closed_trust_review = None;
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
        let Some(saved) = draft
            .original_name
            .as_deref()
            .and_then(|name| self.uploads_ui.upload_presets.find(name))
            .filter(|saved| saved.host == draft.pinned_host || draft.pinned_certificate.is_none())
        else {
            return;
        };
        let repinned = photorig_transfer::DestinationPreset {
            pinned_certificate: draft.pinned_certificate.clone(),
            ..saved.clone()
        };
        self.uploads_ui.upload_presets.upsert(repinned);
        if let Err(error) = self
            .config
            .save_upload_presets(&self.uploads_ui.upload_presets)
        {
            self.report_problem("Upload presets not saved", &error);
        }
    }
}

fn reviewed_draft(window: &SettingsWindow) -> Option<&PresetDraft> {
    window.upload.editing.then_some(&window.upload.draft)
}
