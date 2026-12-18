mod keymap_problems;
mod problem_details;
mod problem_history;
mod toast;

pub(crate) use problem_details::ProblemSource;
pub(crate) use toast::Toast;
pub(in crate::state) use toast::ToastExpiry;
pub(crate) use toast::UndoTarget;

use problem_history::ProblemHistory;

pub(crate) struct Notices {
    toast: Option<Toast>,
    problem_history: ProblemHistory,
    problem_details: Option<ProblemSource>,
    keymap_problems: Vec<String>,
}

impl Notices {
    pub(super) fn new(keymap_problems: Vec<String>) -> Self {
        Self {
            toast: None,
            problem_history: ProblemHistory::default(),
            problem_details: None,
            keymap_problems,
        }
    }
}
