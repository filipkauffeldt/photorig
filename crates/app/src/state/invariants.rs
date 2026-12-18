use super::{Overlay, State};

impl State {
    pub(crate) fn check_invariants(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        self.browsing.check_invariants(self.photos.image_count());
        self.photos
            .check_invariants(self.settings.saved_filters.len());
        self.folder_list
            .check_invariants(matches!(self.overlay, Overlay::FolderSwitcher));
        self.check_the_stack_beneath_holds_real_dialogs();
        self.check_the_stack_beneath_is_empty_when_no_dialog_is_open();
        self.check_the_stack_holds_at_most_one_upload_dialog();
        self.check_the_stack_holds_at_most_one_template_editor();
        self.metadata_tools
            .check_invariants(self.template_editor().is_some());
        self.check_the_stack_holds_at_most_one_settings_window();
        self.check_no_closed_trust_review_is_remembered_while_settings_is_open();
    }

    fn check_the_stack_beneath_holds_real_dialogs(&self) {
        for dialog in &self.beneath {
            debug_assert!(
                !matches!(dialog, Overlay::None),
                "the stack beneath never holds Overlay::None"
            );
        }
    }

    fn check_the_stack_beneath_is_empty_when_no_dialog_is_open(&self) {
        if !matches!(self.overlay, Overlay::None) {
            return;
        }
        debug_assert!(
            self.beneath.is_empty(),
            "no dialog stays stacked beneath Overlay::None"
        );
    }

    fn check_the_stack_holds_at_most_one_upload_dialog(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::UploadDialog(_))) <= 1,
            "the stack holds at most one upload dialog"
        );
    }

    fn check_the_stack_holds_at_most_one_template_editor(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::TemplateEditor(_))) <= 1,
            "the stack holds at most one template editor"
        );
    }

    fn check_the_stack_holds_at_most_one_settings_window(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::Settings(_))) <= 1,
            "the stack holds at most one settings window"
        );
    }

    fn check_no_closed_trust_review_is_remembered_while_settings_is_open(&self) {
        if self.settings_window().is_none() {
            return;
        }
        debug_assert!(
            !self.uploads_ui.remembers_a_closed_trust_review(),
            "an open settings window holds the only trust review"
        );
    }

    fn count_open_dialogs(&self, is_counted: fn(&Overlay) -> bool) -> usize {
        std::iter::once(&self.overlay)
            .chain(&self.beneath)
            .filter(|dialog| is_counted(dialog))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::five_column_state;
    use crate::state::{ConnectionTest, SettingsTab};

    #[test]
    fn check_invariants_accepts_a_freshly_built_state() {
        let state = five_column_state(3);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack beneath never holds Overlay::None")]
    fn check_invariants_rejects_none_stacked_beneath_a_dialog() {
        let mut state = five_column_state(3);
        state.beneath.push(Overlay::None);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "no dialog stays stacked beneath Overlay::None")]
    fn check_invariants_rejects_a_dialog_left_stacked_beneath_none() {
        let mut state = five_column_state(3);
        state.beneath.push(Overlay::Shortcuts);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one upload dialog")]
    fn check_invariants_rejects_an_upload_dialog_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_upload_dialog();
        let first_dialog = std::mem::take(&mut state.overlay);
        state.open_upload_dialog();
        state.beneath.push(first_dialog);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one template editor")]
    fn check_invariants_rejects_a_template_editor_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.overlay = Overlay::TemplateEditor(Box::default());
        state.beneath.push(Overlay::TemplateEditor(Box::default()));

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one settings window")]
    fn check_invariants_rejects_a_settings_window_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_settings(SettingsTab::General);
        state.beneath.push(Overlay::Settings(Box::default()));

        state.check_invariants();
    }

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
        state.overlay = Overlay::Settings(Box::default());

        state.check_invariants();
    }
}
