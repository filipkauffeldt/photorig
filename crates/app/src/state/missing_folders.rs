use std::path::PathBuf;
use std::time::Duration;

use rune::Tx;

use super::State;
use crate::folder_identity::{FolderSet, ViewedFolders};

const SECONDS_BETWEEN_CHECKS: f64 = 3.0;

#[derive(Default)]
pub(crate) struct MissingFolderChecks {
    next_at: Option<f64>,
    wake_is_pending: bool,
    checks_made: usize,
}

impl State {
    pub(crate) fn check_missing_folders_when_due(&mut self, now: f64, transaction: &mut Tx) {
        if !self.lists_a_missing_folder() {
            self.missing_folder_checks.next_at = None;
            return;
        }
        let due_at =
            *(self.missing_folder_checks.next_at).get_or_insert(now + SECONDS_BETWEEN_CHECKS);
        match now >= due_at {
            true => self.check_the_missing_folders(now, transaction),
            false => self.wake_when_a_check_is_due(due_at - now, transaction),
        }
    }

    pub(crate) fn check_the_listed_folders(&mut self, transaction: &mut Tx) {
        let came_or_went =
            (self.recent_folders.iter()).any(|row| row.is_missing == row.path.is_dir());
        if came_or_went {
            self.follow_the_folders_that_came_or_went(transaction);
        }
    }

    #[cfg(test)]
    pub(crate) fn missing_folder_checks(&self) -> usize {
        self.missing_folder_checks.checks_made
    }

    pub(super) fn fall_back_to_the_most_recent_available_view(
        &mut self,
        transaction: &mut Tx,
    ) -> bool {
        let shown = self.folder.viewed();
        let stand_in = (self.settings.views_most_recently_opened_first().into_iter())
            .filter(|viewed| Some(viewed) != shown.as_ref())
            .find(|viewed| self.can_open(viewed));
        let Some(stand_in) = stand_in else {
            return false;
        };
        self.show_without_changing_what_was_opened_last(&stand_in, transaction);
        true
    }

    fn lists_a_missing_folder(&self) -> bool {
        self.recent_folders.iter().any(|row| row.is_missing)
    }

    fn check_the_missing_folders(&mut self, now: f64, transaction: &mut Tx) {
        self.missing_folder_checks = MissingFolderChecks {
            next_at: Some(now + SECONDS_BETWEEN_CHECKS),
            wake_is_pending: false,
            checks_made: self.missing_folder_checks.checks_made + 1,
        };
        let one_came_back =
            (self.recent_folders.iter()).any(|row| row.is_missing && row.path.is_dir());
        if one_came_back {
            self.follow_the_folders_that_came_or_went(transaction);
        }
        self.wake_when_a_check_is_due(SECONDS_BETWEEN_CHECKS, transaction);
    }

    fn wake_when_a_check_is_due(&mut self, wait: f64, transaction: &mut Tx) {
        if self.missing_folder_checks.wake_is_pending || !self.lists_a_missing_folder() {
            return;
        }
        self.missing_folder_checks.wake_is_pending = true;
        transaction.wake_after(Duration::from_secs_f64(wait.max(0.0)));
    }

    fn follow_the_folders_that_came_or_went(&mut self, transaction: &mut Tx) {
        self.refresh_recent_folders();
        if self.switch_to_the_view_waiting_for_its_drive(transaction) {
            return;
        }
        let Some(shown) = self.folder.viewed() else {
            return;
        };
        if FolderSet::of(self.folder.members.clone()) == self.available_folders_of(&shown) {
            return;
        }
        if self.can_open(&shown) {
            self.show_view(&shown, transaction);
            return;
        }
        if !self.fall_back_to_the_most_recent_available_view(transaction) {
            self.show_empty_library(transaction);
        }
    }

    fn switch_to_the_view_waiting_for_its_drive(&mut self, transaction: &mut Tx) -> bool {
        let Some(waiting) = self.view_waiting_for_its_drive.clone() else {
            return false;
        };
        if !self.can_open(&waiting) {
            return false;
        }
        self.view_waiting_for_its_drive = None;
        self.show_view(&waiting, transaction);
        true
    }

    fn available_folders_of(&self, viewed: &ViewedFolders) -> FolderSet {
        let available: Vec<PathBuf> = (self.rows_in(viewed).into_iter())
            .filter(|row| !row.is_missing)
            .map(|row| row.path)
            .collect();
        FolderSet::of(available)
    }

    fn show_without_changing_what_was_opened_last(
        &mut self,
        viewed: &ViewedFolders,
        transaction: &mut Tx,
    ) {
        let folders_by_recency = self.settings.folders_by_recency.clone();
        let views_by_recency = self.settings.views_by_recency.clone();
        self.show_view(viewed, transaction);
        self.settings.folders_by_recency = folders_by_recency;
        self.settings.views_by_recency = views_by_recency;
        self.save_settings();
    }
}
