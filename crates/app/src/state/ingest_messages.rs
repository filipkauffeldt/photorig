use photorig_core::{CardId, FileCounts, IngestEvent};
use rune::Tx;

use super::grid::PlaceInGrid;
use super::{Placeholder, State, ViewMode};
use crate::contained_panic::StoppedUnexpectedly;
use crate::ingest::{ArrivalKey, CardOrigin, CardStatus, FailedFile, IngestMessage, IngestState};
use crate::metadata::HalvesRead;
use crate::problem::Problem;

impl State {
    pub(crate) fn apply_ingest_messages(&mut self, transaction: &mut Tx) -> bool {
        let messages = self.ingest.inbox.take();
        if messages.is_empty() {
            return false;
        }
        let was_idle = self.ingest.is_idle();
        let place = self.place_to_keep_while_photos_arrive();
        let mut grid_changed = false;
        for message in messages {
            grid_changed |= self.apply_ingest_message(message, transaction);
        }
        if grid_changed {
            self.reorder(transaction);
            self.follow_first_arrival();
            if let Some(place) = place {
                self.keep_place_in_grid(place, transaction);
            }
        }
        if !was_idle && self.ingest.is_idle() {
            self.ingest.retire_finished_sessions();
            self.drop_quit_confirmation_once_work_ends();
        }
        true
    }

    fn place_to_keep_while_photos_arrive(&self) -> Option<PlaceInGrid> {
        let keeps = self.browsing.view_mode() == ViewMode::Grid
            && !self.browsing.awaits_arrivals_at_the_top();
        keeps.then(|| self.place_to_keep_in_grid()).flatten()
    }

    fn follow_first_arrival(&mut self) {
        if !self.browsing.awaits_arrivals_at_the_top()
            || self.browsing.view_mode() != ViewMode::Grid
        {
            return;
        }
        if let Some(first) = self.browsing.order().first()
            && first != self.browsing.cursor()
        {
            self.select(first);
        }
    }

    fn apply_ingest_message(&mut self, message: IngestMessage, transaction: &mut Tx) -> bool {
        match message {
            IngestMessage::Copy { event, halves } => {
                let halves = halves.map(|read| *read);
                return self.apply_copy_event(*event, halves, transaction);
            }
            IngestMessage::CardRejected { card, problem } => self.reject_card(card, problem),
            IngestMessage::NotStarted { cards, problem } => {
                for card in cards {
                    self.reject_card(card, problem.clone());
                }
            }
            IngestMessage::VolumeAppeared { card, media } => {
                self.offer_card(card, media, CardOrigin::MountedVolume);
                self.check_the_listed_folders(transaction);
            }
            IngestMessage::VolumeDisappeared(card) => {
                self.ingest.available.remove_volume(card);
                self.check_the_listed_folders(transaction);
            }
            IngestMessage::Folder { serial, event } => self.apply_folder_event(serial, event),
            IngestMessage::CardEjected {
                card,
                label,
                result,
            } => self.apply_card_ejected(card, &label, result),
            IngestMessage::CardSurveyed {
                card,
                history,
                survey,
            } => self.record_survey_for(card, history, survey),
            IngestMessage::LeftOnCardCounted { card, left } => {
                self.ingest.available.record_left_on_card(card, left)
            }
            IngestMessage::FreeSpaceMeasured { folder, available } => {
                self.ingest.record_free_space(folder, available)
            }
        }
        false
    }

    fn reject_card(&mut self, card: CardId, problem: Problem) {
        self.notices.show_failure(problem.clone());
        if self.ingest.watched_folder(card).is_some() {
            self.ingest.reject_watched_batch(card, problem);
        } else if let Some(run) = self.ingest.run_mut(card) {
            run.status = CardStatus::Rejected(problem);
        }
    }

    fn apply_copy_event(
        &mut self,
        event: IngestEvent,
        halves: Option<HalvesRead>,
        transaction: &mut Tx,
    ) -> bool {
        match event {
            IngestEvent::CardListed {
                card,
                files,
                total_bytes,
            } => {
                self.ingest.record_card_listing(card, total_bytes);
                self.list_arrivals(card, files);
            }
            IngestEvent::HalfJoined {
                card, id, partner, ..
            } => {
                let key = ArrivalKey { card, photo: id };
                self.ingest.arrivals.note_partner(key, partner);
                return false;
            }
            IngestEvent::FileCopied {
                card,
                record,
                preview_jpeg,
            } => {
                let key = ArrivalKey {
                    card,
                    photo: record.id,
                };
                self.land(key, record, preview_jpeg, halves, transaction);
            }
            IngestEvent::FileSkipped { card, id, .. } => {
                self.give_up_on(ArrivalKey { card, photo: id }, Placeholder::Withdrawn);
            }
            IngestEvent::FileFailed {
                card,
                id,
                name,
                error,
            } => {
                self.ingest.record_card_failure(
                    card,
                    FailedFile {
                        name,
                        reason: error,
                        copied_anyway: false,
                    },
                );
                self.give_up_on(ArrivalKey { card, photo: id }, Placeholder::Failed);
            }
            IngestEvent::FileTimed { card, name, timing } => {
                self.ingest.record_card_timing(card, &timing);
                self.ingest.timing_log.append(&name, &timing);
                return false;
            }
            IngestEvent::Progress {
                card,
                files_done,
                files_total,
                bytes_done,
                bytes_total,
                counts,
            } => {
                self.ingest.record_card_progress(
                    card,
                    (files_done, files_total),
                    (bytes_done, bytes_total),
                    counts,
                );
                return false;
            }
            IngestEvent::MetadataSkipped { card, name, reason } => {
                self.report_skipped_metadata(card, name, reason);
                return false;
            }
            IngestEvent::CardFinished { card } => self.finish_card(card),
            IngestEvent::CardRemoved { card } => self.remove_card(card),
            IngestEvent::CardFailed { card } => self.fail_card(card),
            IngestEvent::CardDetected { .. } => return false,
        }
        true
    }

    fn report_skipped_metadata(&mut self, card: CardId, name: String, reason: String) {
        let summary = format!("Metadata not applied: {name}");
        self.notices
            .show_failure(Problem::new(summary, reason.clone()));
        let failure = FailedFile {
            name,
            reason: format!("metadata not applied: {reason}"),
            copied_anyway: true,
        };
        self.ingest.record_card_failure(card, failure);
    }

    fn finish_card(&mut self, card: CardId) {
        let was_stopped = self.ingest.run_mut(card).is_none();
        if let Some(run) = self.ingest.run_mut(card) {
            run.finish();
        }
        self.withdraw_unfinished(card);
        if was_stopped && self.ingest.is_idle() {
            self.ingest.retire_finished_sessions();
        }
        if self.ingest.watched_folder(card).is_some() {
            return self.ingest.end_watched_batch(card);
        }
        self.eject_finished_card_if_asked(card);
        self.survey_finished_card_if_on_the_open_sheet(card);
    }

    fn fail_card(&mut self, card: CardId) {
        let problem = Problem::new("Ingest failed", StoppedUnexpectedly.to_string());
        self.notices.show_failure(problem.clone());
        self.withdraw_unfinished(card);
        if self.ingest.watched_folder(card).is_some() {
            return self.ingest.reject_watched_batch(card, problem);
        }
        if let Some(run) = self.ingest.run_mut(card) {
            run.status = CardStatus::Failed(problem);
        }
        self.survey_finished_card_if_on_the_open_sheet(card);
    }

    fn remove_card(&mut self, card: CardId) {
        self.withdraw_unfinished(card);
        if self.ingest.watched_folder(card).is_some() {
            return self.ingest.offer_watched_files_again(card);
        }
        if let Some(run) = self.ingest.run_mut(card) {
            run.status = CardStatus::Removed;
            self.notices.show_notice("Card removed".to_owned());
        }
    }
}

impl IngestState {
    pub(crate) fn dismiss_summary(&mut self) {
        if self.cards_are_idle() {
            self.runs.clear();
        }
    }

    fn record_card_listing(&mut self, card: CardId, total_bytes: u64) {
        if let Some(run) = self.run_mut(card) {
            run.record_listing(total_bytes);
        }
    }

    fn record_card_failure(&mut self, card: CardId, failure: FailedFile) {
        eprintln!("ingest: {}", failure.reason);
        if let Some(run) = self.run_mut(card) {
            run.record_failure(failure);
        }
    }

    fn record_card_timing(&mut self, card: CardId, timing: &photorig_core::FileTiming) {
        if let Some(run) = self.run_mut(card) {
            run.record_timing(timing);
        }
    }

    fn record_card_progress(
        &mut self,
        card: CardId,
        (files_done, files_total): (u32, u32),
        (bytes_done, bytes_total): (u64, u64),
        counts: FileCounts,
    ) {
        if let Some(run) = self.run_mut(card) {
            run.record_progress(files_done, files_total, bytes_done, bytes_total, counts);
        }
    }
}
