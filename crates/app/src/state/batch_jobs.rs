use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::Waker;

use crate::inbox::{Inbox, Post};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BatchJobId(u64);

impl BatchJobId {
    pub(crate) fn number(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobProgress {
    Determinate { done: usize, total: usize },
    Indeterminate,
}

impl JobProgress {
    pub(crate) fn counts(self) -> Option<(usize, usize)> {
        match self {
            JobProgress::Determinate { done, total } => Some((done.min(total), total)),
            JobProgress::Indeterminate => None,
        }
    }

    pub(crate) fn fraction(self) -> Option<f32> {
        let (done, total) = self.counts()?;
        match total {
            0 => Some(0.0),
            _ => Some(done as f32 / total as f32),
        }
    }

    fn with_total(self, total: usize) -> Self {
        match self {
            JobProgress::Determinate { done, .. } => JobProgress::Determinate {
                done: done.min(total),
                total,
            },
            JobProgress::Indeterminate => JobProgress::Indeterminate,
        }
    }

    fn with_done(self, done: usize) -> Self {
        match self {
            JobProgress::Determinate { total, .. } => JobProgress::Determinate {
                done: done.min(total),
                total,
            },
            JobProgress::Indeterminate => JobProgress::Indeterminate,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BatchJobView {
    pub(crate) id: BatchJobId,
    pub(crate) label: String,
    pub(crate) detail: Option<String>,
    pub(crate) progress: JobProgress,
    pub(crate) cancellable: bool,
    pub(crate) cancelling: bool,
}

enum JobEvent {
    Advanced {
        id: BatchJobId,
        done: usize,
        detail: Option<String>,
    },
    Resized {
        id: BatchJobId,
        total: usize,
    },
    Finished(BatchJobId),
}

pub(crate) struct BatchJobHandle {
    id: BatchJobId,
    cancelled: Arc<AtomicBool>,
    post: Post<JobEvent>,
}

impl BatchJobHandle {
    pub(crate) fn id(&self) -> BatchJobId {
        self.id
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub(crate) fn advance(&self, done: usize, detail: Option<String>) {
        self.post.send(JobEvent::Advanced {
            id: self.id,
            done,
            detail,
        });
    }

    pub(crate) fn resize(&self, total: usize) {
        self.post.send(JobEvent::Resized { id: self.id, total });
    }

    pub(crate) fn finish(self) {
        drop(self);
    }
}

impl Drop for BatchJobHandle {
    fn drop(&mut self) {
        self.post.send(JobEvent::Finished(self.id));
    }
}

struct BatchJobEntry {
    view: BatchJobView,
    loses_work_when_stopped: bool,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct BatchJobs {
    next_id: u64,
    active: Vec<BatchJobEntry>,
    inbox: Inbox<JobEvent>,
}

impl BatchJobs {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    pub(crate) fn start(
        &mut self,
        label: impl Into<String>,
        progress: JobProgress,
        cancellable: bool,
    ) -> BatchJobHandle {
        let behind_earlier_work =
            (self.active.iter()).position(|entry| !entry.loses_work_when_stopped);
        let position = behind_earlier_work.unwrap_or(self.active.len());
        self.start_at(position, label.into(), progress, cancellable, true)
    }

    pub(crate) fn start_behind_the_work(
        &mut self,
        label: impl Into<String>,
        progress: JobProgress,
    ) -> BatchJobHandle {
        self.start_at(self.active.len(), label.into(), progress, false, false)
    }

    fn start_at(
        &mut self,
        position: usize,
        label: String,
        progress: JobProgress,
        cancellable: bool,
        loses_work_when_stopped: bool,
    ) -> BatchJobHandle {
        let id = BatchJobId(self.next_id);
        self.next_id += 1;
        let cancelled = Arc::new(AtomicBool::new(false));
        let entry = BatchJobEntry {
            view: BatchJobView {
                id,
                label,
                detail: None,
                progress,
                cancellable,
                cancelling: false,
            },
            loses_work_when_stopped,
            cancelled: cancelled.clone(),
        };
        self.active.insert(position, entry);
        BatchJobHandle {
            id,
            cancelled,
            post: self.inbox.post(),
        }
    }

    pub(crate) fn cancel(&mut self, id: BatchJobId) -> bool {
        let Some(entry) = self.active.iter_mut().find(|entry| entry.view.id == id) else {
            return false;
        };
        if !entry.view.cancellable || entry.view.cancelling {
            return false;
        }
        entry.view.cancelling = true;
        entry.cancelled.store(true, Ordering::Relaxed);
        true
    }

    pub(crate) fn apply_events(&mut self) -> bool {
        let events = self.inbox.take();
        let changed = !events.is_empty();
        for event in events {
            match event {
                JobEvent::Advanced { id, done, detail } => self.record_progress(id, done, detail),
                JobEvent::Resized { id, total } => self.record_total(id, total),
                JobEvent::Finished(id) => self.active.retain(|entry| entry.view.id != id),
            }
        }
        changed
    }

    fn record_progress(&mut self, id: BatchJobId, done: usize, detail: Option<String>) {
        let Some(entry) = self.active.iter_mut().find(|entry| entry.view.id == id) else {
            return;
        };
        entry.view.progress = entry.view.progress.with_done(done);
        entry.view.detail = detail;
    }

    fn record_total(&mut self, id: BatchJobId, total: usize) {
        let Some(entry) = self.active.iter_mut().find(|entry| entry.view.id == id) else {
            return;
        };
        entry.view.progress = entry.view.progress.with_total(total);
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.active.is_empty()
    }

    pub(crate) fn would_lose_work_when_stopped(&self) -> bool {
        (self.active.iter()).any(|entry| entry.loses_work_when_stopped)
    }

    pub(crate) fn active(&self) -> impl ExactSizeIterator<Item = &BatchJobView> {
        self.active.iter().map(|entry| &entry.view)
    }

    pub(crate) fn primary(&self) -> Option<&BatchJobView> {
        self.active().next()
    }

    pub(crate) fn extra_count(&self) -> usize {
        self.active.len().saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn determinate(total: usize) -> JobProgress {
        JobProgress::Determinate { done: 0, total }
    }

    fn only_job(jobs: &BatchJobs) -> &BatchJobView {
        jobs.primary().expect("a job is running")
    }

    #[test]
    fn a_started_job_is_active_until_its_handle_finishes() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting to Finals", determinate(10), true);

        assert!(!jobs.is_idle());
        assert_eq!(only_job(&jobs).label, "Exporting to Finals");
        handle.finish();
        assert!(jobs.apply_events());

        assert!(jobs.is_idle());
    }

    #[test]
    fn a_handle_dropped_without_finishing_still_clears_its_job() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(3), true);

        drop(handle);
        jobs.apply_events();

        assert!(jobs.is_idle());
    }

    #[test]
    fn a_panicking_worker_still_clears_its_job() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(3), true);

        let worker = std::thread::spawn(move || {
            let _owned_by_the_worker = handle;
            panic!("the worker fails");
        });
        assert!(worker.join().is_err());
        jobs.apply_events();

        assert!(jobs.is_idle());
    }

    #[test]
    fn advancing_updates_the_counts_and_the_detail() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(240), true);

        handle.advance(42, Some("_DSC8341.JPG".into()));
        jobs.apply_events();

        let job = only_job(&jobs);
        assert_eq!(job.progress.counts(), Some((42, 240)));
        assert_eq!(job.detail.as_deref(), Some("_DSC8341.JPG"));
    }

    #[test]
    fn advancing_without_a_detail_clears_the_previous_one() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(5), true);
        handle.advance(1, Some("a.jpg".into()));
        handle.advance(2, None);

        jobs.apply_events();

        assert_eq!(only_job(&jobs).detail, None);
    }

    #[test]
    fn resizing_a_job_changes_its_total_and_keeps_the_count_done() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Saving metadata", determinate(2), false);
        handle.advance(1, None);

        handle.resize(5);
        jobs.apply_events();

        assert_eq!(only_job(&jobs).progress.counts(), Some((1, 5)));
    }

    #[test]
    fn shrinking_a_job_below_the_count_done_holds_the_count_at_the_new_total() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Saving metadata", determinate(6), false);
        handle.advance(5, None);

        handle.resize(3);
        jobs.apply_events();

        assert_eq!(only_job(&jobs).progress.counts(), Some((3, 3)));
    }

    #[test]
    fn resizing_an_indeterminate_job_changes_nothing() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Deleting", JobProgress::Indeterminate, false);

        handle.resize(4);
        jobs.apply_events();

        assert_eq!(only_job(&jobs).progress, JobProgress::Indeterminate);
    }

    #[test]
    fn progress_past_the_total_is_held_at_the_total() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(4), true);

        handle.advance(9, None);
        jobs.apply_events();

        let progress = only_job(&jobs).progress;
        assert_eq!(progress.counts(), Some((4, 4)));
        assert_eq!(progress.fraction(), Some(1.0));
    }

    #[test]
    fn a_job_with_nothing_to_do_has_an_empty_bar_instead_of_dividing_by_zero() {
        let progress = JobProgress::Determinate { done: 0, total: 0 };

        assert_eq!(progress.fraction(), Some(0.0));
    }

    #[test]
    fn an_indeterminate_job_shows_no_counts_and_ignores_progress() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Deleting 3 photos", JobProgress::Indeterminate, false);

        handle.advance(2, None);
        jobs.apply_events();

        let progress = only_job(&jobs).progress;
        assert_eq!(progress, JobProgress::Indeterminate);
        assert_eq!(progress.counts(), None);
        assert_eq!(progress.fraction(), None);
    }

    #[test]
    fn cancelling_raises_the_flag_the_worker_reads() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(5), true);

        assert!(!handle.is_cancelled());
        assert!(jobs.cancel(only_job(&jobs).id));

        assert!(handle.is_cancelled());
        assert!(only_job(&jobs).cancelling);
    }

    #[test]
    fn a_job_that_cannot_be_cancelled_ignores_the_request() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Deleting", JobProgress::Indeterminate, false);

        assert!(!jobs.cancel(only_job(&jobs).id));

        assert!(!handle.is_cancelled());
        assert!(!only_job(&jobs).cancelling);
    }

    #[test]
    fn cancelling_twice_or_after_finishing_does_nothing() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(5), true);
        let id = only_job(&jobs).id;
        assert!(jobs.cancel(id));
        assert!(!jobs.cancel(id));

        handle.finish();
        jobs.apply_events();

        assert!(!jobs.cancel(id));
    }

    #[test]
    fn jobs_run_side_by_side_in_start_order() {
        let mut jobs = BatchJobs::default();
        let export = jobs.start("Exporting", determinate(5), true);
        let _delete = jobs.start("Deleting", JobProgress::Indeterminate, false);

        let labels: Vec<&str> = jobs.active().map(|job| job.label.as_str()).collect();
        assert_eq!(labels, ["Exporting", "Deleting"]);
        assert_eq!(only_job(&jobs).label, "Exporting");
        assert_eq!(jobs.extra_count(), 1);

        export.finish();
        jobs.apply_events();

        assert_eq!(only_job(&jobs).label, "Deleting");
        assert_eq!(jobs.extra_count(), 0);
    }

    #[test]
    fn work_started_later_goes_before_a_job_that_loses_nothing() {
        let mut jobs = BatchJobs::default();
        let _reading = jobs.start_behind_the_work("Reading", determinate(9));
        assert!(!jobs.is_idle() && !jobs.would_lose_work_when_stopped());

        let _export = jobs.start("Exporting", determinate(5), true);
        let _delete = jobs.start("Deleting", JobProgress::Indeterminate, false);

        let labels: Vec<&str> = jobs.active().map(|job| job.label.as_str()).collect();
        assert_eq!(labels, ["Exporting", "Deleting", "Reading"]);
        assert!(jobs.would_lose_work_when_stopped());
    }

    #[test]
    fn every_job_gets_its_own_id() {
        let mut jobs = BatchJobs::default();
        let _first = jobs.start("First", JobProgress::Indeterminate, false);
        let _second = jobs.start("Second", JobProgress::Indeterminate, false);

        let ids: Vec<BatchJobId> = jobs.active().map(|job| job.id).collect();
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn progress_that_arrives_after_the_job_finished_is_ignored() {
        let mut jobs = BatchJobs::default();
        let handle = jobs.start("Exporting", determinate(5), true);
        let late = BatchJobHandle {
            id: only_job(&jobs).id,
            cancelled: Arc::default(),
            post: jobs.inbox.post(),
        };
        handle.finish();
        jobs.apply_events();

        late.advance(3, None);
        jobs.apply_events();

        assert!(jobs.is_idle());
    }
}
