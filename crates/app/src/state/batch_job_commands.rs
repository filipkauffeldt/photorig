use rune::Tx;

use super::BatchJobId;
use super::slow_job::WorkCounts;
use super::{Overlay, State};

impl State {
    pub(crate) fn show_background_work_when_slow(
        &mut self,
        now: f64,
        transaction: &mut Tx,
    ) -> bool {
        let saving = self.metadata.save_wave().map(|wave| WorkCounts {
            done: wave.done,
            total: wave.total,
        });
        let reading = self.photos.reading_progress();
        let jobs = &mut self.batch_jobs;
        let saving_shown = self.saving_metadata.follow(saving, now, jobs, transaction);
        let reading_shown = self.reading_photos.follow(reading, now, jobs, transaction);
        saving_shown || reading_shown
    }

    pub(crate) fn apply_batch_job_events(&mut self) -> bool {
        let changed = self.batch_jobs.apply_events();
        if changed && self.batch_jobs.is_idle() {
            self.close_the_batch_jobs_popover();
        }
        if changed && !self.batch_jobs.would_lose_work_when_stopped() {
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
