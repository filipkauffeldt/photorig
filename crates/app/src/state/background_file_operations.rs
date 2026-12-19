use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use rune::{Tx, Waker};

use super::file_history::FileUndoStep;
use super::file_operation::FileOperation;
use super::{BatchJobHandle, BatchJobId, JobProgress, State};
use crate::file_ops::BatchOutcome;
use crate::inbox::{Inbox, Post};
use crate::library;
use crate::problem::Problem;
use crate::work_gate::WorkGate;

#[cfg(test)]
const FINISH_IN_PLACE_ATTEMPTS: usize = 5_000;
#[cfg(test)]
const FINISH_IN_PLACE_PAUSE: std::time::Duration = std::time::Duration::from_millis(2);

pub(crate) enum FileOperationReport {
    Copied {
        destination: PathBuf,
        outcome: BatchOutcome,
    },
    Moved {
        destination: PathBuf,
        folders_when_asked: Vec<PathBuf>,
        outcome: BatchOutcome,
    },
    Renamed {
        folders_when_asked: Vec<PathBuf>,
        outcome: BatchOutcome,
    },
    Undone {
        step: FileUndoStep,
        folders_when_asked: Vec<PathBuf>,
        outcome: BatchOutcome,
    },
}

#[derive(Default)]
pub(crate) struct FileOperations {
    inbox: Inbox<FileOperationReport>,
    job: Option<BatchJobId>,
    gate: WorkGate,
}

impl FileOperations {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    pub(crate) fn post(&self) -> Post<FileOperationReport> {
        self.inbox.post()
    }

    #[cfg(test)]
    pub(crate) fn hold_workers(&self) {
        self.gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn release_workers(&self) {
        self.gate.release();
    }
}

impl State {
    pub(crate) fn apply_file_operation_reports(&mut self, transaction: &mut Tx) -> bool {
        let reports = self.file_operations.inbox.take();
        let changed = !reports.is_empty();
        for report in reports {
            match report {
                FileOperationReport::Copied {
                    destination,
                    outcome,
                } => self.report_copied(&destination, outcome, transaction),
                FileOperationReport::Moved {
                    destination,
                    folders_when_asked,
                    outcome,
                } => self.report_moved(&destination, &folders_when_asked, outcome, transaction),
                FileOperationReport::Renamed {
                    folders_when_asked,
                    outcome,
                } => self.report_renamed(&folders_when_asked, outcome, transaction),
                FileOperationReport::Undone {
                    step,
                    folders_when_asked,
                    outcome,
                } => self.report_undone(step, &folders_when_asked, outcome, transaction),
            }
        }
        changed
    }

    pub(super) fn refuse_while_a_file_operation_runs(&mut self) -> bool {
        let running = (self.file_operations.job).is_some_and(|job| self.batch_jobs.is_running(job));
        if running {
            self.notices
                .show_notice("Wait for the copy, move or rename in progress to finish".into());
        }
        running
    }

    pub(super) fn start_file_operation(
        &mut self,
        operation: FileOperation,
        label: String,
        photo_count: usize,
        work: impl FnOnce(&BatchJobHandle, &WorkGate) -> FileOperationReport + Send + 'static,
    ) -> bool {
        let progress = JobProgress::Determinate {
            done: 0,
            total: photo_count,
        };
        let job = self.batch_jobs.start(label, progress, true);
        self.file_operations.job = Some(job.id());
        let post = self.file_operations.post();
        let gate = self.file_operations.gate.clone();
        let spawned = std::thread::Builder::new()
            .name("file-operation".into())
            .spawn(move || {
                post.send(work(&job, &gate));
                job.finish();
            });
        let Err(failure) = spawned else {
            return true;
        };
        self.notices.show_failure(Problem::new(
            operation.failure_summary(),
            format!("cannot start a worker thread: {failure}"),
        ));
        false
    }
}

#[cfg(test)]
impl State {
    pub(crate) fn finish_the_file_operation_in_place(&mut self, transaction: &mut Tx) {
        for _ in 0..FINISH_IN_PLACE_ATTEMPTS {
            self.apply_batch_job_events();
            self.apply_file_operation_reports(transaction);
            if self.batch_jobs.is_idle() {
                return;
            }
            std::thread::sleep(FINISH_IN_PLACE_PAUSE);
        }
        panic!("the file operation never finished");
    }
}

pub(super) fn announce_each_photo_unless_cancelled<'job>(
    job: &'job BatchJobHandle,
    gate: &'job WorkGate,
) -> impl FnMut(usize, &Path) -> ControlFlow<()> + 'job {
    move |position, photo| {
        gate.wait_while_held();
        if job.is_cancelled() {
            return ControlFlow::Break(());
        }
        job.advance(position, Some(library::file_name(photo)));
        ControlFlow::Continue(())
    }
}
