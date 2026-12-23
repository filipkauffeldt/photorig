use std::path::PathBuf;
use std::time::Duration;

use rune::Tx;

use super::super::folder_listing::RecencyToKeep;
use super::super::{Reach, State, reach_of};
use super::FolderList;
use crate::folder_identity::{FolderSet, ViewedFolders, same_folder};
use crate::inbox::Inbox;

const SECONDS_BETWEEN_CHECKS: f64 = 3.0;

struct FolderPresence {
    folder: PathBuf,
    reach: Reach,
}

#[derive(Default)]
pub(super) struct FolderPresenceChecks {
    next_at: Option<f64>,
    wake_is_pending: bool,
    is_checking: bool,
    checks_made: usize,
    inbox: Inbox<Vec<FolderPresence>>,
}

impl FolderPresenceChecks {
    pub(super) fn wake_through(&self, waker: rune::Waker) {
        self.inbox.wake_through(waker);
    }
}

impl FolderList {
    pub(in crate::state) fn check_presence_when_due(
        &mut self,
        watched: Vec<PathBuf>,
        now: f64,
        transaction: &mut Tx,
    ) {
        if watched.is_empty() {
            self.presence.next_at = None;
            return;
        }
        let due_at = *(self.presence.next_at).get_or_insert(now + SECONDS_BETWEEN_CHECKS);
        if now < due_at {
            self.wake_when_a_check_is_due(due_at - now, transaction);
            return;
        }
        self.presence.next_at = Some(now + SECONDS_BETWEEN_CHECKS);
        self.presence.wake_is_pending = false;
        self.start_checking_off_the_ui_thread(watched);
        self.wake_when_a_check_is_due(SECONDS_BETWEEN_CHECKS, transaction);
    }

    pub(crate) fn apply_folder_presence_reports(&mut self) -> bool {
        let reports = self.presence.inbox.take();
        let mut came_or_went = false;
        for report in reports {
            self.presence.is_checking = false;
            came_or_went |= self.differs_from_the_list(&report);
            self.note_the_reported_reach(&report);
        }
        came_or_went
    }

    pub(in crate::state) fn probe_listed_folders_for_changed_reach(&mut self) -> bool {
        let probed: Vec<(PathBuf, Reach)> = (self.folders.iter())
            .map(|row| (row.path.clone(), reach_of(&row.path)))
            .collect();
        let changed =
            (self.folders.iter().zip(&probed)).any(|(row, (_, reach))| row.reach != *reach);
        for (folder, reach) in probed {
            self.note_reach_of(&folder, reach);
        }
        changed
    }

    fn note_the_reported_reach(&mut self, report: &[FolderPresence]) {
        for presence in report {
            self.note_reach_of(&presence.folder, presence.reach);
        }
    }

    #[cfg(test)]
    pub(crate) fn folder_presence_checks(&self) -> usize {
        self.presence.checks_made
    }

    fn start_checking_off_the_ui_thread(&mut self, watched: Vec<PathBuf>) {
        if self.presence.is_checking {
            return;
        }
        let post = self.presence.inbox.post();
        let spawned = std::thread::Builder::new()
            .name("folder-presence".into())
            .spawn(move || post.send(presence_of(watched)));
        match spawned {
            Ok(_) => {
                self.presence.is_checking = true;
                self.presence.checks_made += 1;
            }
            Err(failure) => eprintln!("folder presence: {failure}"),
        }
    }

    fn differs_from_the_list(&self, report: &[FolderPresence]) -> bool {
        report.iter().any(|presence| {
            let listed_reach = (self.folders.iter())
                .find(|row| same_folder(&row.path, &presence.folder))
                .map_or(Reach::Readable, |row| row.reach);
            listed_reach != presence.reach
        })
    }

    fn wake_when_a_check_is_due(&mut self, wait: f64, transaction: &mut Tx) {
        if self.presence.wake_is_pending {
            return;
        }
        self.presence.wake_is_pending = true;
        transaction.wake_after(Duration::from_secs_f64(wait.max(0.0)));
    }

    pub(in crate::state) fn available_folders_of(&self, viewed: &ViewedFolders) -> FolderSet {
        let available: Vec<PathBuf> = (self.rows_in(viewed).into_iter())
            .filter(|row| !row.is_out_of_reach())
            .map(|row| row.path)
            .collect();
        FolderSet::of(available)
    }
}

impl State {
    pub(crate) fn check_folder_presence_when_due(&mut self, now: f64, transaction: &mut Tx) {
        let watched = self.folders_to_watch();
        self.folder_list
            .check_presence_when_due(watched, now, transaction);
    }

    pub(crate) fn apply_folder_presence_reports(&mut self, transaction: &mut Tx) -> bool {
        let came_or_went = self.folder_list.apply_folder_presence_reports();
        if came_or_went {
            self.follow_the_folders_that_came_or_went(transaction);
        }
        came_or_went
    }

    pub(crate) fn check_the_listed_folders(&mut self, transaction: &mut Tx) {
        let came_or_went = self.folder_list.probe_listed_folders_for_changed_reach();
        if came_or_went {
            self.follow_the_folders_that_came_or_went(transaction);
        }
    }

    pub(in crate::state) fn fall_back_to_the_most_recent_available_view(
        &mut self,
        transaction: &mut Tx,
    ) -> bool {
        let shown = self.folder.viewed();
        let history = &self.folder_list.history;
        let stand_in = (history.views_most_recently_opened_first().into_iter())
            .filter(|viewed| Some(viewed) != shown.as_ref())
            .find(|viewed| self.folder_list.can_open(viewed));
        let Some(stand_in) = stand_in else {
            return false;
        };
        self.show_without_changing_what_was_opened_last(&stand_in, transaction);
        true
    }

    fn folders_to_watch(&self) -> Vec<PathBuf> {
        let missing = (self.folder_list.rows().iter())
            .filter(|row| row.is_out_of_reach())
            .map(|row| row.path.clone());
        self.folder.members.iter().cloned().chain(missing).collect()
    }

    fn follow_the_folders_that_came_or_went(&mut self, transaction: &mut Tx) {
        self.refresh_recent_folders();
        if self.switch_to_the_view_waiting_for_its_drive(transaction) {
            return;
        }
        // Following now would replace the listing of the folder being opened.
        if self.folder_listing.awaits_a_wanted_view() {
            return;
        }
        self.replace_the_gone_folders_of_the_shown_view(transaction);
    }

    pub(in crate::state) fn leave_the_shown_view_if_any_of_it_is_gone(
        &mut self,
        transaction: &mut Tx,
    ) {
        let missing: Vec<&PathBuf> = (self.folder_list.rows().iter())
            .filter(|row| row.is_out_of_reach())
            .map(|row| &row.path)
            .collect();
        let is_gone = |member: &PathBuf| missing.iter().any(|path| same_folder(path, member));
        if self.folder.members.iter().any(is_gone) {
            self.replace_the_gone_folders_of_the_shown_view(transaction);
        }
    }

    fn replace_the_gone_folders_of_the_shown_view(&mut self, transaction: &mut Tx) {
        let Some(shown) = self.folder.viewed() else {
            return;
        };
        if FolderSet::of(self.folder.members.clone())
            == self.folder_list.available_folders_of(&shown)
        {
            return;
        }
        if self.folder_list.can_open(&shown) {
            self.show_view(&shown, transaction);
        } else if !self.fall_back_to_the_most_recent_available_view(transaction) {
            self.show_empty_library(transaction);
        }
        self.folder_listing.mark_the_awaited_as_a_replacement();
    }

    fn switch_to_the_view_waiting_for_its_drive(&mut self, transaction: &mut Tx) -> bool {
        let Some(waiting) = self.folder_list.take_the_waiting_view_if_it_can_open() else {
            return false;
        };
        self.show_view(&waiting, transaction);
        true
    }

    fn show_without_changing_what_was_opened_last(
        &mut self,
        viewed: &ViewedFolders,
        transaction: &mut Tx,
    ) {
        let recency = RecencyToKeep::of(&self.folder_list.history);
        self.folder_listing
            .keep_the_recency_of_the_next_listing(recency);
        self.show_view(viewed, transaction);
        self.restore_the_recency_nobody_listed_for();
    }
}

fn presence_of(folders: Vec<PathBuf>) -> Vec<FolderPresence> {
    (folders.into_iter())
        .map(|folder| FolderPresence {
            reach: reach_of(&folder),
            folder,
        })
        .collect()
}
