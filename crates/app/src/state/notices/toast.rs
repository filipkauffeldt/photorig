use std::error::Error;
use std::time::Duration;

use super::{Notices, ProblemSource};
use crate::error::describe;
use crate::metadata::{MetadataError, StepId};
use crate::problem::Problem;

const SHOWN_FOR: Duration = Duration::from_secs(5);
const CRASH_NOTICE_SHOWN_FOR: Duration = Duration::from_secs(20);
const CRASH_NOTICE: &str = "PhotoRig quit unexpectedly last time.";
const HIDDEN_CROP_NOTICE: &str = "Crop hidden";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UndoTarget {
    Metadata(StepId),
    FileOperation,
    CaptureTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::state) enum ToastExpiry {
    NoToast,
    StillShowing,
    Wait(Duration),
    Expired,
}

pub(crate) struct Toast {
    pub(crate) message: String,
    pub(crate) detail: Option<String>,
    pub(crate) undo: Option<UndoTarget>,
    pub(crate) copies_diagnostics: bool,
    pub(crate) shows_hidden_crop: bool,
    pub(crate) wraps_message: bool,
    shown_for: Duration,
    expires_at: Option<f64>,
}

impl Toast {
    pub(super) fn showing(
        message: String,
        detail: Option<String>,
        undo: Option<UndoTarget>,
    ) -> Self {
        Self {
            message,
            detail,
            undo,
            copies_diagnostics: false,
            shows_hidden_crop: false,
            wraps_message: false,
            shown_for: SHOWN_FOR,
            expires_at: None,
        }
    }
}

impl Notices {
    pub(crate) fn toast(&self) -> Option<&Toast> {
        self.toast.as_ref()
    }

    pub(in crate::state) fn show_undo_toast(&mut self, message: String, step: StepId) {
        self.toast = Some(Toast::showing(
            message,
            None,
            Some(UndoTarget::Metadata(step)),
        ));
    }

    pub(in crate::state) fn show_crop_paste_toast(
        &mut self,
        message: String,
        step: Option<StepId>,
        offers_to_show_crops: bool,
    ) {
        self.toast = Some(Toast {
            shows_hidden_crop: offers_to_show_crops,
            wraps_message: true,
            ..Toast::showing(message, None, step.map(UndoTarget::Metadata))
        });
    }

    pub(in crate::state) fn show_file_undo_toast(&mut self, message: String) {
        self.toast = Some(Toast::showing(
            message,
            None,
            Some(UndoTarget::FileOperation),
        ));
    }

    pub(in crate::state) fn show_capture_time_undo_toast(&mut self, message: String) {
        self.toast = Some(Toast::showing(message, None, Some(UndoTarget::CaptureTime)));
    }

    pub(in crate::state) fn dismiss_undo_toast(&mut self) {
        self.toast.take_if(|toast| toast.undo.is_some());
    }

    pub(in crate::state) fn dismiss_metadata_undo_toast(&mut self) {
        self.toast
            .take_if(|toast| matches!(toast.undo, Some(UndoTarget::Metadata(_))));
    }

    pub(in crate::state) fn dismiss_capture_time_undo_toast(&mut self) {
        self.toast
            .take_if(|toast| matches!(toast.undo, Some(UndoTarget::CaptureTime)));
    }

    pub(in crate::state) fn report<Value>(
        &mut self,
        outcome: Result<Value, MetadataError>,
    ) -> Option<Value> {
        outcome
            .map_err(|error| self.report_problem(&failure_message(&error), &error))
            .ok()
    }

    pub(crate) fn show_notice(&mut self, message: String) {
        self.toast = Some(Toast::showing(message, None, None));
    }

    pub(in crate::state) fn show_hidden_crop_notice(&mut self) {
        self.toast = Some(Toast {
            shows_hidden_crop: true,
            ..Toast::showing(HIDDEN_CROP_NOTICE.to_owned(), None, None)
        });
    }

    pub(crate) fn report_problem(&mut self, message: &str, error: &dyn Error) {
        self.show_failure(Problem::new(message, describe(error)));
    }

    pub(in crate::state) fn log_problem(&mut self, problem: &Problem) {
        match &problem.detail {
            Some(detail) => eprintln!("{}: {detail}", problem.summary),
            None => eprintln!("{}", problem.summary),
        }
        self.problem_history.remember(problem);
    }

    pub(crate) fn show_failure(&mut self, problem: Problem) {
        self.log_problem(&problem);
        self.toast = Some(Toast::showing(problem.summary, problem.detail, None));
    }

    pub(crate) fn show_unannounced_crash(&mut self, crash_text: String) {
        self.toast = Some(Toast {
            copies_diagnostics: true,
            shown_for: CRASH_NOTICE_SHOWN_FOR,
            ..Toast::showing(CRASH_NOTICE.to_owned(), Some(crash_text), None)
        });
    }

    pub(in crate::state) fn show_message(&mut self, message: String) {
        self.toast = Some(Toast::showing(message, None, None));
    }

    pub(in crate::state) fn take_undo_target(&mut self) -> Option<UndoTarget> {
        self.toast.take().and_then(|toast| toast.undo)
    }

    pub(in crate::state) fn clear_toast(&mut self) {
        self.toast = None;
    }

    pub(in crate::state) fn expire_toast(&mut self, now: f64) -> ToastExpiry {
        let is_being_read = self.problem_details == Some(ProblemSource::Toast);
        let Some(toast) = &mut self.toast else {
            return ToastExpiry::NoToast;
        };
        if is_being_read {
            toast.expires_at = None;
            return ToastExpiry::StillShowing;
        }
        match toast.expires_at {
            None => {
                toast.expires_at = Some(now + toast.shown_for.as_secs_f64());
                ToastExpiry::Wait(toast.shown_for)
            }
            Some(expires_at) if now >= expires_at => {
                self.toast = None;
                ToastExpiry::Expired
            }
            Some(_) => ToastExpiry::StillShowing,
        }
    }
}

fn failure_message(error: &MetadataError) -> String {
    let MetadataError::Load { path, .. } = error;
    format!("Unreadable metadata: {}", crate::library::file_name(path))
}
