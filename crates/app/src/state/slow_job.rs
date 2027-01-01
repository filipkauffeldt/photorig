use rune::{Tx, WakeKey};

use super::{BatchJobHandle, BatchJobs, JobProgress};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WorkCounts {
    pub(super) done: usize,
    pub(super) total: usize,
}

pub(super) struct SlowJob {
    label: &'static str,
    seconds_before_it_shows: f64,
    becomes_slow: WakeKey,
    loses_work_when_stopped: bool,
    first_seen_at: Option<f64>,
    shown: Option<ShownJob>,
}

struct ShownJob {
    handle: BatchJobHandle,
    reported: WorkCounts,
}

impl ShownJob {
    fn report(&mut self, counts: WorkCounts) {
        if counts == self.reported {
            return;
        }
        if counts.total != self.reported.total {
            self.handle.resize(counts.total);
        }
        self.handle.advance(counts.done, None);
        self.reported = counts;
    }
}

impl SlowJob {
    pub(super) fn saving_metadata() -> Self {
        Self {
            label: "Saving metadata",
            seconds_before_it_shows: 0.25,
            becomes_slow: WakeKey::new(1),
            loses_work_when_stopped: true,
            first_seen_at: None,
            shown: None,
        }
    }

    pub(super) fn reading_photos() -> Self {
        Self {
            label: "Reading",
            seconds_before_it_shows: 1.0,
            becomes_slow: WakeKey::new(2),
            loses_work_when_stopped: false,
            first_seen_at: None,
            shown: None,
        }
    }

    pub(super) fn follow(
        &mut self,
        running: Option<WorkCounts>,
        now: f64,
        batch_jobs: &mut BatchJobs,
        transaction: &mut Tx,
    ) -> bool {
        let Some(counts) = running else {
            self.stop_following(transaction);
            return false;
        };
        if let Some(shown) = &mut self.shown {
            shown.report(counts);
            return false;
        }
        let slow_from = *self.first_seen_at.get_or_insert(now) + self.seconds_before_it_shows;
        if now < slow_from {
            transaction.wake_at_key(self.becomes_slow, slow_from);
            return false;
        }
        self.shown = Some(self.show(counts, batch_jobs));
        true
    }

    pub(super) fn start_over(&mut self) {
        self.first_seen_at = None;
        self.shown = None;
    }

    fn show(&self, counts: WorkCounts, batch_jobs: &mut BatchJobs) -> ShownJob {
        let progress = JobProgress::Determinate {
            done: counts.done,
            total: counts.total,
        };
        let handle = match self.loses_work_when_stopped {
            true => batch_jobs.start(self.label, progress, false),
            false => batch_jobs.start_behind_the_work(self.label, progress),
        };
        ShownJob {
            handle,
            reported: counts,
        }
    }

    fn stop_following(&mut self, transaction: &mut Tx) {
        if self.first_seen_at.is_none() {
            return;
        }
        transaction.cancel_wake(self.becomes_slow);
        self.start_over();
    }
}
