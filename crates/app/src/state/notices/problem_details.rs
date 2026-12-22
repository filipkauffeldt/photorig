use photorig_core::CardId;
use photorig_transfer::JobId;

use super::Notices;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProblemSource {
    Card(CardId),
    IngestSummary,
    IngestSheet,
    UploadJob(JobId),
    ConnectionTest,
    CaptionStartRule(usize),
    Toast,
    UnsavedMetadata,
}

impl ProblemSource {
    pub(crate) fn button_key(self) -> String {
        match self {
            Self::Card(card) => format!("card{}-details", card.0),
            Self::IngestSummary => "ingest-summary-details".to_owned(),
            Self::IngestSheet => "ingest-problem-details".to_owned(),
            Self::UploadJob(job) => format!("job{}-details", job.0),
            Self::ConnectionTest => "preset-test-details".to_owned(),
            Self::CaptionStartRule(position) => format!("caption-rule{position}-details"),
            Self::Toast => "toast-details".to_owned(),
            Self::UnsavedMetadata => "unsaved-details".to_owned(),
        }
    }
}

impl Notices {
    pub(crate) fn show_problem_details(&mut self, source: ProblemSource) {
        self.problem_details = Some(source);
    }

    pub(crate) fn close_problem_details(&mut self) {
        self.problem_details = None;
    }

    pub(crate) fn problem_details(&self) -> Option<ProblemSource> {
        self.problem_details
    }
}
