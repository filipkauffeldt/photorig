use super::super::connection_trust::reviewed_draft;
use super::UploadsUi;
use crate::state::{ConnectionTest, SettingsWindow};
use crate::upload::connection_test::TestOutcome;

pub(crate) struct ClosedTrustReview {
    destination: String,
    tested_as: String,
    untrusted: bool,
}

impl UploadsUi {
    pub(in crate::state) fn remember_a_closed_trust_review(&mut self, window: &SettingsWindow) {
        let Some(draft) = reviewed_draft(window) else {
            return;
        };
        let untrusted = matches!(draft.test, ConnectionTest::Untrusted(_));
        let still_testing = draft.test == ConnectionTest::Running;
        let Some(destination) = draft.original_name.clone() else {
            return;
        };
        if untrusted || still_testing {
            self.closed_trust_review = Some(ClosedTrustReview {
                destination,
                tested_as: draft.name.text.trim().to_owned(),
                untrusted,
            });
        }
    }

    pub(in crate::state) fn note_the_test_of_a_closed_review(
        &mut self,
        preset_name: &str,
        outcome: &TestOutcome,
    ) {
        if let Some(review) = &mut self.closed_trust_review
            && review.tested_as == preset_name
        {
            review.untrusted = matches!(outcome, TestOutcome::Untrusted(_));
        }
    }

    pub(in crate::state) fn remembers_a_closed_trust_review(&self) -> bool {
        self.closed_trust_review.is_some()
    }

    pub(in crate::state) fn remembers_an_untrusted_review_of(
        &self,
        destination_name: &str,
    ) -> bool {
        self.closed_trust_review
            .as_ref()
            .is_some_and(|review| review.destination == destination_name && review.untrusted)
    }

    pub(in crate::state) fn forget_the_closed_trust_review(&mut self) {
        self.closed_trust_review = None;
    }
}
