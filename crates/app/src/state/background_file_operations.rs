use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use rune::{Tx, Waker};

use super::file_history::FileUndoStep;
use super::file_operation::FileOperation;
use super::{BatchJobHandle, HoldingWork, JobProgress, State};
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

impl FileOperationReport {
    fn outcome(&self) -> &BatchOutcome {
        match self {
            Self::Copied { outcome, .. }
            | Self::Moved { outcome, .. }
            | Self::Renamed { outcome, .. }
            | Self::Undone { outcome, .. } => outcome,
        }
    }
}

#[derive(Default)]
pub(crate) struct FileOperations {
    inbox: Inbox<FileOperationReport>,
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
    pub(crate) fn hold_workers_after(&self, more_photos: usize) {
        self.gate.hold_after(more_photos);
    }

    #[cfg(test)]
    pub(crate) fn release_workers(&self) {
        self.gate.release();
    }

    #[cfg(test)]
    pub(crate) fn release_workers_into_a_panic(&self) {
        self.gate.release_into_a_panic();
    }
}

impl State {
    pub(crate) fn apply_file_operation_reports(&mut self, transaction: &mut Tx) -> bool {
        let reports = self.file_operations.inbox.take();
        let changed = !reports.is_empty();
        for report in reports {
            // Files may have moved that the report does not list.
            if report.outcome().stopped_unexpectedly() {
                self.holds.postpone_the_refresh();
            }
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
        if changed {
            self.resume_what_waited_for_the_photos(transaction);
        }
        changed
    }

    // `moved_files` holds, for each photo in the order the operation takes them, the files it
    // moves; a copy moves none.
    pub(super) fn start_file_operation(
        &mut self,
        operation: FileOperation,
        label: String,
        photo_count: usize,
        moved_files: Vec<Vec<PathBuf>>,
        work: impl FnOnce(&mut BeforeEachPhoto<'_>) -> FileOperationReport + Send + 'static,
    ) -> bool {
        let progress = JobProgress::Determinate {
            done: 0,
            total: photo_count,
        };
        let job = self.batch_jobs.start(label, progress, true);
        let held = moved_files.iter().flatten().cloned().collect();
        self.hold_photos(HoldingWork::FileOperation, job.id(), held);
        let saves_flushed = self.metadata.fence_saves();
        let unsaved = self.metadata.unsaved();
        let post = self.file_operations.post();
        let gate = self.file_operations.gate.clone();
        let spawned = std::thread::Builder::new()
            .name("file-operation".into())
            .spawn(move || {
                saves_flushed.wait();
                let report = {
                    let mut announce = announce_each_photo_unless_cancelled(&job, &gate);
                    work(&mut |position, photo| {
                        announce(position, photo)?;
                        for file in moved_files.get(position).into_iter().flatten() {
                            unsaved.remember_before_the_operation(file);
                        }
                        ControlFlow::Continue(())
                    })
                };
                post.send(report);
                job.finish();
            });
        let Err(failure) = spawned else {
            return true;
        };
        self.release_photos(&[], Vec::new());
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

pub(super) type BeforeEachPhoto<'work> = dyn FnMut(usize, &Path) -> ControlFlow<()> + 'work;

fn announce_each_photo_unless_cancelled<'job>(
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
