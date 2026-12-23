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
        self.overlay.check_invariants();
        self.metadata_tools
            .check_invariants(self.overlay.template_editor().is_some());
        self.check_the_batch_jobs_popover_has_jobs_to_show();
        self.uploads_ui
            .check_invariants(self.overlay.settings_window().is_some());
    }

    fn check_the_batch_jobs_popover_has_jobs_to_show(&self) {
        debug_assert!(
            self.overlay
                .count_open_dialogs(|dialog| matches!(dialog, Overlay::BatchJobs))
                == 0
                || !self.batch_jobs.is_idle(),
            "the batch jobs popover is only open while a job runs"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::five_column_state;

    #[test]
    fn check_invariants_accepts_a_freshly_built_state() {
        let state = five_column_state(3);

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
