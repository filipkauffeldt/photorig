use std::path::PathBuf;
use std::time::Duration;

use rune::Tx;

use super::{Reach, State, reach_of};
use crate::folder_identity::{FolderSet, ViewedFolders, same_folder};
use crate::inbox::Inbox;

const SECONDS_BETWEEN_CHECKS: f64 = 3.0;

struct FolderPresence {
    folder: PathBuf,
    reach: Reach,
}

#[derive(Default)]
pub(crate) struct FolderPresenceChecks {
    next_at: Option<f64>,
    wake_is_pending: bool,
    is_checking: bool,
    checks_made: usize,
    inbox: Inbox<Vec<FolderPresence>>,
}

impl FolderPresenceChecks {
    pub(crate) fn wake_through(&self, waker: rune::Waker) {
        self.inbox.wake_through(waker);
    }
}

impl State {
    pub(crate) fn check_folder_presence_when_due(&mut self, now: f64, transaction: &mut Tx) {
        let watched = self.folders_to_watch();
        if watched.is_empty() {
            self.folder_list.folder_presence.next_at = None;
            return;
        }
        let due_at =
            *(self.folder_list.folder_presence.next_at).get_or_insert(now + SECONDS_BETWEEN_CHECKS);
        if now < due_at {
            self.wake_when_a_check_is_due(due_at - now, transaction);
            return;
        }
        self.folder_list.folder_presence.next_at = Some(now + SECONDS_BETWEEN_CHECKS);
        self.folder_list.folder_presence.wake_is_pending = false;
        self.start_checking_off_the_ui_thread(watched);
        self.wake_when_a_check_is_due(SECONDS_BETWEEN_CHECKS, transaction);
    }

    pub(crate) fn apply_folder_presence_reports(&mut self, transaction: &mut Tx) -> bool {
        let reports = self.folder_list.folder_presence.inbox.take();
        let mut came_or_went = false;
        for report in reports {
            self.folder_list.folder_presence.is_checking = false;
            came_or_went |= self.differs_from_the_list(&report);
        }
        if came_or_went {
            self.follow_the_folders_that_came_or_went(transaction);
        }
        came_or_went
    }

    pub(crate) fn check_the_listed_folders(&mut self, transaction: &mut Tx) {
        let came_or_went =
            (self.folder_list.recent_folders.iter()).any(|row| row.reach != reach_of(&row.path));
        if came_or_went {
            self.follow_the_folders_that_came_or_went(transaction);
        }
    }

    #[cfg(test)]
    pub(crate) fn folder_presence_checks(&self) -> usize {
        self.folder_list.folder_presence.checks_made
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

    fn folders_to_watch(&self) -> Vec<PathBuf> {
        let missing = (self.folder_list.recent_folders.iter())
            .filter(|row| row.is_out_of_reach())
            .map(|row| row.path.clone());
        self.folder.members.iter().cloned().chain(missing).collect()
    }

    fn start_checking_off_the_ui_thread(&mut self, watched: Vec<PathBuf>) {
        if self.folder_list.folder_presence.is_checking {
            return;
        }
        let post = self.folder_list.folder_presence.inbox.post();
        let spawned = std::thread::Builder::new()
            .name("folder-presence".into())
            .spawn(move || post.send(presence_of(watched)));
        match spawned {
            Ok(_) => {
                self.folder_list.folder_presence.is_checking = true;
                self.folder_list.folder_presence.checks_made += 1;
            }
            Err(failure) => eprintln!("folder presence: {failure}"),
        }
    }

    fn differs_from_the_list(&self, report: &[FolderPresence]) -> bool {
        report.iter().any(|presence| {
            let listed_reach = (self.folder_list.recent_folders.iter())
                .find(|row| same_folder(&row.path, &presence.folder))
                .map_or(Reach::Readable, |row| row.reach);
            listed_reach != presence.reach
        })
    }

    fn wake_when_a_check_is_due(&mut self, wait: f64, transaction: &mut Tx) {
        if self.folder_list.folder_presence.wake_is_pending {
            return;
        }
        self.folder_list.folder_presence.wake_is_pending = true;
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
        let Some(waiting) = self.folder_list.view_waiting_for_its_drive.clone() else {
            return false;
        };
        if !self.can_open(&waiting) {
            return false;
        }
        self.folder_list.view_waiting_for_its_drive = None;
        self.show_view(&waiting, transaction);
        true
    }

    fn available_folders_of(&self, viewed: &ViewedFolders) -> FolderSet {
        let available: Vec<PathBuf> = (self.rows_in(viewed).into_iter())
            .filter(|row| !row.is_out_of_reach())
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

fn presence_of(folders: Vec<PathBuf>) -> Vec<FolderPresence> {
    (folders.into_iter())
        .map(|folder| FolderPresence {
            reach: reach_of(&folder),
            folder,
        })
        .collect()
}
