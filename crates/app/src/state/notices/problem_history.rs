use std::collections::VecDeque;

use super::Notices;
use crate::diagnostics::RECENT_PROBLEMS_SHOWN;
use crate::problem::Problem;

#[derive(Debug, Default)]
pub(super) struct ProblemHistory(VecDeque<Problem>);

impl ProblemHistory {
    pub(super) fn remember(&mut self, problem: &Problem) {
        self.0.push_back(problem.clone());
        while self.0.len() > RECENT_PROBLEMS_SHOWN {
            self.0.pop_front();
        }
    }

    pub(super) fn recent(&self) -> Vec<Problem> {
        self.0.iter().cloned().collect()
    }
}

impl Notices {
    pub(in crate::state) fn recent_problems(&self) -> Vec<Problem> {
        self.problem_history.recent()
    }
}
