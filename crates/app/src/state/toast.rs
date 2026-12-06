use std::error::Error;
use std::time::Duration;

use rune::Tx;

use super::{ProblemSource, State};
use crate::error::describe;
use crate::metadata::{MetadataError, StepId};
use crate::problem::Problem;

const SHOWN_FOR: Duration = Duration::from_secs(5);
const CRASH_NOTICE_SHOWN_FOR: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UndoTarget {
    Metadata(StepId),
    FileOperation,
    CaptureTime,
}

pub(crate) struct Toast {
    pub(crate) message: String,
    pub(crate) detail: Option<String>,
    pub(crate) undo: Option<UndoTarget>,
    pub(crate) copies_diagnostics: bool,
    shown_for: Duration,
    expires_at: Option<f64>,
}

impl Toast {
    fn showing(message: String, detail: Option<String>, undo: Option<UndoTarget>) -> Self {
        Self {
            message,
            detail,
            undo,
            copies_diagnostics: false,
            shown_for: SHOWN_FOR,
            expires_at: None,
        }
    }
}

impl State {
    pub(super) fn show_undo_toast(&mut self, message: String, step: StepId) {
        self.toast = Some(Toast::showing(
            message,
            None,
            Some(UndoTarget::Metadata(step)),
        ));
    }

    pub(super) fn show_file_undo_toast(&mut self, message: String) {
        self.toast = Some(Toast::showing(
            message,
            None,
            Some(UndoTarget::FileOperation),
        ));
    }

    pub(super) fn show_capture_time_undo_toast(&mut self, message: String) {
        self.toast = Some(Toast::showing(message, None, Some(UndoTarget::CaptureTime)));
    }

    pub(super) fn dismiss_undo_toast(&mut self) {
        self.toast.take_if(|toast| toast.undo.is_some());
    }

    pub(super) fn report<Value>(&mut self, outcome: Result<Value, MetadataError>) -> Option<Value> {
        outcome
            .map_err(|error| self.report_problem(&failure_message(&error), &error))
            .ok()
    }

    pub(crate) fn show_notice(&mut self, message: String) {
        self.toast = Some(Toast::showing(message, None, None));
    }

    pub(crate) fn report_problem(&mut self, message: &str, error: &dyn Error) {
        self.show_failure(Problem::new(message, describe(error)));
    }

    pub(crate) fn show_failure(&mut self, problem: Problem) {
        match &problem.detail {
            Some(detail) => eprintln!("{}: {detail}", problem.summary),
            None => eprintln!("{}", problem.summary),
        }
        self.remember_problem(&problem);
        self.toast = Some(Toast::showing(problem.summary, problem.detail, None));
    }

    pub(crate) fn show_crash_notice(&mut self, message: String, detail: String) {
        self.toast = Some(Toast {
            copies_diagnostics: true,
            shown_for: CRASH_NOTICE_SHOWN_FOR,
            ..Toast::showing(message, Some(detail), None)
        });
    }

    pub(crate) fn show_message(&mut self, message: String) {
        self.toast = Some(Toast::showing(message, None, None));
    }

    pub(crate) fn expire_toast(&mut self, now: f64, transaction: &mut Tx) -> bool {
        let is_being_read = self.problem_details == Some(ProblemSource::Toast);
        let Some(toast) = &mut self.toast else {
            return false;
        };
        if is_being_read {
            toast.expires_at = None;
            return false;
        }
        match toast.expires_at {
            None => {
                toast.expires_at = Some(now + toast.shown_for.as_secs_f64());
                transaction.wake_after(toast.shown_for);
                false
            }
            Some(expires_at) if now >= expires_at => {
                self.toast = None;
                true
            }
            Some(_) => false,
        }
    }
}

fn failure_message(error: &MetadataError) -> String {
    let (what, path) = match error {
        MetadataError::Load { path, .. } => ("Unreadable metadata", path),
        MetadataError::Save { path, .. } => ("Metadata not saved", path),
    };
    format!("{what}: {}", crate::library::file_name(path))
}
