use std::error::Error;
use std::time::Duration;

use rune::Tx;

use super::{ProblemSource, State};
use crate::error::describe;
use crate::metadata::{MetadataError, StepId};
use crate::problem::Problem;

const SHOWN_FOR: Duration = Duration::from_secs(5);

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
    expires_at: Option<f64>,
}

impl State {
    pub(super) fn show_undo_toast(&mut self, message: String, step: StepId) {
        self.toast = Some(Toast {
            message,
            detail: None,
            undo: Some(UndoTarget::Metadata(step)),
            expires_at: None,
        });
    }

    pub(super) fn show_file_undo_toast(&mut self, message: String) {
        self.toast = Some(Toast {
            message,
            detail: None,
            undo: Some(UndoTarget::FileOperation),
            expires_at: None,
        });
    }

    pub(super) fn show_capture_time_undo_toast(&mut self, message: String) {
        self.toast = Some(Toast {
            message,
            detail: None,
            undo: Some(UndoTarget::CaptureTime),
            expires_at: None,
        });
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
        self.toast = Some(Toast {
            message,
            detail: None,
            undo: None,
            expires_at: None,
        });
    }

    pub(crate) fn report_problem(&mut self, message: &str, error: &dyn Error) {
        self.show_failure(Problem::new(message, describe(error)));
    }

    pub(crate) fn show_failure(&mut self, problem: Problem) {
        match &problem.detail {
            Some(detail) => eprintln!("{}: {detail}", problem.summary),
            None => eprintln!("{}", problem.summary),
        }
        self.toast = Some(Toast {
            message: problem.summary,
            detail: problem.detail,
            undo: None,
            expires_at: None,
        });
    }

    pub(crate) fn show_message(&mut self, message: String) {
        self.toast = Some(Toast {
            message,
            detail: None,
            undo: None,
            expires_at: None,
        });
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
                toast.expires_at = Some(now + SHOWN_FOR.as_secs_f64());
                transaction.wake_after(SHOWN_FOR);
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
