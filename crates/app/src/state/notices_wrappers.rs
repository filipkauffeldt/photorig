use std::error::Error;

use super::{ProblemSource, State};
use crate::metadata::{MetadataError, StepId};
use crate::problem::Problem;

impl State {
    pub(super) fn show_undo_toast(&mut self, message: String, step: StepId) {
        self.notices.show_undo_toast(message, step);
    }

    pub(super) fn show_file_undo_toast(&mut self, message: String) {
        self.notices.show_file_undo_toast(message);
    }

    pub(super) fn show_capture_time_undo_toast(&mut self, message: String) {
        self.notices.show_capture_time_undo_toast(message);
    }

    pub(super) fn dismiss_undo_toast(&mut self) {
        self.notices.dismiss_undo_toast();
    }

    pub(super) fn report<Value>(&mut self, outcome: Result<Value, MetadataError>) -> Option<Value> {
        self.notices.report(outcome)
    }

    pub(crate) fn show_notice(&mut self, message: String) {
        self.notices.show_notice(message);
    }

    pub(crate) fn report_problem(&mut self, message: &str, error: &dyn Error) {
        self.notices.report_problem(message, error);
    }

    pub(crate) fn show_failure(&mut self, problem: Problem) {
        self.notices.show_failure(problem);
    }

    pub(crate) fn show_unannounced_crash(&mut self, crash_text: String) {
        self.notices.show_unannounced_crash(crash_text);
    }

    pub(crate) fn show_message(&mut self, message: String) {
        self.notices.show_message(message);
    }

    pub(crate) fn show_problem_details(&mut self, source: ProblemSource) {
        self.notices.show_problem_details(source);
    }

    pub(crate) fn close_problem_details(&mut self) {
        self.notices.close_problem_details();
    }
}
