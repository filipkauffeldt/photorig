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
            .check_invariants(matches!(self.overlay.top, Overlay::FolderSwitcher));
        self.check_the_stack_beneath_holds_real_dialogs();
        self.check_the_stack_beneath_is_empty_when_no_dialog_is_open();
        self.check_the_stack_holds_at_most_one_upload_dialog();
        self.check_the_stack_holds_at_most_one_template_editor();
        self.metadata_tools
            .check_invariants(self.template_editor().is_some());
        self.check_the_stack_holds_at_most_one_settings_window();
        self.check_the_batch_jobs_popover_has_jobs_to_show();
        self.uploads_ui
            .check_invariants(self.settings_window().is_some());
    }

    fn check_the_stack_beneath_holds_real_dialogs(&self) {
        for dialog in &self.overlay.beneath {
            debug_assert!(
                !matches!(dialog, Overlay::None),
                "the stack beneath never holds Overlay::None"
            );
        }
    }

    fn check_the_stack_beneath_is_empty_when_no_dialog_is_open(&self) {
        if !matches!(self.overlay.top, Overlay::None) {
            return;
        }
        debug_assert!(
            self.overlay.beneath.is_empty(),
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

    fn check_the_batch_jobs_popover_has_jobs_to_show(&self) {
        debug_assert!(
            self.count_open_dialogs(|dialog| matches!(dialog, Overlay::BatchJobs)) == 0
                || !self.batch_jobs.is_idle(),
            "the batch jobs popover is only open while a job runs"
        );
    }

    fn count_open_dialogs(&self, is_counted: fn(&Overlay) -> bool) -> usize {
        std::iter::once(&self.overlay.top)
            .chain(&self.overlay.beneath)
            .filter(|dialog| is_counted(dialog))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SettingsTab;
    use crate::state::tests::five_column_state;

    #[test]
    fn check_invariants_accepts_a_freshly_built_state() {
        let state = five_column_state(3);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack beneath never holds Overlay::None")]
    fn check_invariants_rejects_none_stacked_beneath_a_dialog() {
        let mut state = five_column_state(3);
        state.overlay.beneath.push(Overlay::None);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "no dialog stays stacked beneath Overlay::None")]
    fn check_invariants_rejects_a_dialog_left_stacked_beneath_none() {
        let mut state = five_column_state(3);
        state.overlay.beneath.push(Overlay::Shortcuts);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one upload dialog")]
    fn check_invariants_rejects_an_upload_dialog_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_upload_dialog();
        let first_dialog = std::mem::take(&mut state.overlay.top);
        state.open_upload_dialog();
        state.overlay.beneath.push(first_dialog);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one template editor")]
    fn check_invariants_rejects_a_template_editor_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.overlay.top = Overlay::TemplateEditor(Box::default());
        state
            .overlay
            .beneath
            .push(Overlay::TemplateEditor(Box::default()));

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the stack holds at most one settings window")]
    fn check_invariants_rejects_a_settings_window_stacked_beneath_another() {
        let mut state = five_column_state(3);
        state.open_settings(SettingsTab::General);
        state
            .overlay
            .beneath
            .push(Overlay::Settings(Box::default()));

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the batch jobs popover is only open while a job runs")]
    fn check_invariants_rejects_the_batch_jobs_popover_with_no_job_running() {
        let mut state = five_column_state(3);
        state.overlay.top = Overlay::BatchJobs;

        state.check_invariants();
    }
}
