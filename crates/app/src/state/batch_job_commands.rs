use super::BatchJobId;
use super::{Overlay, State};

impl State {
    pub(crate) fn apply_batch_job_events(&mut self) -> bool {
        let changed = self.batch_jobs.apply_events();
        if changed && self.batch_jobs.is_idle() {
            self.close_the_batch_jobs_popover();
            self.drop_quit_confirmation_once_work_ends();
        }
        changed
    }

    pub(crate) fn toggle_batch_jobs_popover(&mut self) {
        match self.overlay.top {
            Overlay::BatchJobs => self.close_overlay(),
            Overlay::None if !self.batch_jobs.is_idle() => {
                self.commit_open_field();
                self.overlay.top = Overlay::BatchJobs;
            }
            _ => {}
        }
    }

    pub(crate) fn cancel_batch_job(&mut self, id: BatchJobId) {
        if self.batch_jobs.cancel(id) {
            self.stop_the_batch_cancelled_while_opening(id);
            self.stop_the_crop_paste_cancelled(id);
        }
    }

    fn close_the_batch_jobs_popover(&mut self) {
        self.overlay
            .remove_beneath(|dialog| matches!(dialog, Overlay::BatchJobs));
        if matches!(self.overlay.top, Overlay::BatchJobs) {
            self.close_overlay();
        }
    }
}
