use photorig_core::CardId;
use photorig_transfer::JobId;

use super::{ConnectionTest, Overlay, ProblemSource, SettingsTab, State, UploadPhase, Uploads};
use crate::ingest::{IngestState, problem_details_of};

impl State {
    pub(crate) fn shown_problem_details(&self) -> Option<(ProblemSource, String)> {
        let source = self.notices.problem_details()?;
        Some((source, self.detail_of(source)?))
    }

    pub(crate) fn forget_vanished_problem_details(&mut self) -> bool {
        let vanished =
            self.notices.problem_details().is_some() && self.shown_problem_details().is_none();
        if vanished {
            self.notices.close_problem_details();
        }
        vanished
    }

    fn detail_of(&self, source: ProblemSource) -> Option<String> {
        match source {
            ProblemSource::Card(card) => self.ingest.problem_detail_in_the_card_rows(card),
            ProblemSource::IngestSummary => self.ingest.problem_details_in_the_ingest_summary(),
            ProblemSource::IngestSheet => self.ingest_sheet_detail(),
            ProblemSource::UploadJob(job) => self.uploads.upload_failure_of(job),
            ProblemSource::ConnectionTest => self.connection_test_detail(),
            ProblemSource::CaptionStartRule(position) => self.caption_start_rule_detail(position),
            ProblemSource::Toast => self.notices.toast()?.detail.clone(),
            ProblemSource::UnsavedMetadata => self.unsaved_metadata_detail(),
        }
    }

    fn ingest_sheet_detail(&self) -> Option<String> {
        if !matches!(self.overlay.top, Overlay::Ingest) {
            return None;
        }
        self.ingest
            .sheet_problem(
                self.metadata_tools.active_template_file.as_deref(),
                &self.settings.code_replacement_files,
            )?
            .detail
    }

    fn caption_start_rule_detail(&self, position: usize) -> Option<String> {
        let shows_the_rules = matches!(&self.overlay.top, Overlay::Settings(window)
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
        let Overlay::Settings(window) = &self.overlay.top else {
            return None;
        };
        match &window.upload.draft.test {
            ConnectionTest::Failed(problem) => problem.detail.clone(),
            _ => None,
        }
    }
}

impl IngestState {
    fn problem_detail_in_the_card_rows(&self, card: CardId) -> Option<String> {
        if let Some(folder) = self.watched_folder(card) {
            return folder.progress.problem_details();
        }
        if self.cards_are_idle() {
            return None;
        }
        let run = self.runs.iter().find(|run| run.card == card)?;
        run.problem_details()
    }

    fn problem_details_in_the_ingest_summary(&self) -> Option<String> {
        match self.cards_are_idle() {
            true => problem_details_of(&self.runs),
            false => None,
        }
    }
}

impl Uploads {
    fn upload_failure_of(&self, job: JobId) -> Option<String> {
        let view = self.view_of(job)?;
        match view.phase {
            UploadPhase::Failed => view.failure.clone(),
            _ => None,
        }
    }
}
