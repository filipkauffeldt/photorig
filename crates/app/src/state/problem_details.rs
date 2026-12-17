use photorig_core::CardId;
use photorig_transfer::JobId;

use super::{ConnectionTest, Overlay, SettingsTab, State, UploadPhase};
use crate::ingest::problem_details_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProblemSource {
    Card(CardId),
    IngestSummary,
    IngestSheet,
    UploadJob(JobId),
    ConnectionTest,
    CaptionStartRule(usize),
    Toast,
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
        }
    }
}

impl State {
    pub(crate) fn show_problem_details(&mut self, source: ProblemSource) {
        self.problem_details = Some(source);
    }

    pub(crate) fn close_problem_details(&mut self) {
        self.problem_details = None;
    }

    pub(crate) fn shown_problem_details(&self) -> Option<(ProblemSource, String)> {
        let source = self.problem_details?;
        Some((source, self.detail_of(source)?))
    }

    pub(crate) fn forget_vanished_problem_details(&mut self) -> bool {
        let vanished = self.problem_details.is_some() && self.shown_problem_details().is_none();
        if vanished {
            self.close_problem_details();
        }
        vanished
    }

    fn detail_of(&self, source: ProblemSource) -> Option<String> {
        match source {
            ProblemSource::Card(card) => self.problem_detail_in_the_card_rows(card),
            ProblemSource::IngestSummary => self.problem_details_in_the_ingest_summary(),
            ProblemSource::IngestSheet => self.ingest_sheet_detail(),
            ProblemSource::UploadJob(job) => self.upload_failure_of(job),
            ProblemSource::ConnectionTest => self.connection_test_detail(),
            ProblemSource::CaptionStartRule(position) => self.caption_start_rule_detail(position),
            ProblemSource::Toast => self.toast.as_ref()?.detail.clone(),
        }
    }

    fn problem_detail_in_the_card_rows(&self, card: CardId) -> Option<String> {
        if self.ingest.is_idle() {
            return None;
        }
        let run = self.ingest.runs.iter().find(|run| run.card == card)?;
        run.problem_details()
    }

    fn problem_details_in_the_ingest_summary(&self) -> Option<String> {
        match self.ingest.is_idle() {
            true => problem_details_of(&self.ingest.runs),
            false => None,
        }
    }

    fn ingest_sheet_detail(&self) -> Option<String> {
        if !matches!(self.overlay, Overlay::Ingest) {
            return None;
        }
        self.ingest_sheet_problem()?.detail
    }

    fn upload_failure_of(&self, job: JobId) -> Option<String> {
        let view = self.uploads.view_of(job)?;
        match view.phase {
            UploadPhase::Failed => view.failure.clone(),
            _ => None,
        }
    }

    fn caption_start_rule_detail(&self, position: usize) -> Option<String> {
        let shows_the_rules = matches!(&self.overlay, Overlay::Settings(window)
            if window.tab == SettingsTab::Metadata);
        if !shows_the_rules {
            return None;
        }
        self.settings
            .caption_start
            .in_order()
            .get(position)?
            .problem()?
            .detail
    }

    fn connection_test_detail(&self) -> Option<String> {
        let Overlay::Settings(window) = &self.overlay else {
            return None;
        };
        match &window.upload.draft.test {
            ConnectionTest::Failed(problem) => problem.detail.clone(),
            _ => None,
        }
    }
}
