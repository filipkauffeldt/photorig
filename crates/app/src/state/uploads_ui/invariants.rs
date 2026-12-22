use super::UploadsUi;

impl UploadsUi {
    pub(in crate::state) fn check_invariants(&self, settings_is_open: bool) {
        self.check_no_closed_trust_review_is_remembered_while_settings_is_open(settings_is_open);
    }

    fn check_no_closed_trust_review_is_remembered_while_settings_is_open(
        &self,
        settings_is_open: bool,
    ) {
        if !settings_is_open {
            return;
        }
        debug_assert!(
            !self.remembers_a_closed_trust_review(),
            "an open settings window holds the only trust review"
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::state::tests::five_column_state;
    use crate::state::{ConnectionTest, Overlay, SettingsTab};

    #[test]
    #[should_panic(expected = "an open settings window holds the only trust review")]
    fn check_invariants_rejects_a_closed_review_kept_while_settings_is_open() {
        let mut state = five_column_state(3);
        state.open_settings(SettingsTab::Upload);
        state.start_new_preset();
        let draft = state.preset_draft_mut().unwrap();
        draft.original_name = Some("agency".to_owned());
        draft.test = ConnectionTest::Running;
        state.close_every_dialog();
        state.overlay.top = Overlay::Settings(Box::default());

        state.check_invariants();
    }
}
