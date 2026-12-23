mod counts;
mod invariants;
mod list;
mod memory;
mod nesting;
mod opening;
mod presence;
mod readings;
mod saved_views;
mod switcher;

#[cfg(test)]
pub(crate) use list::REACH_CHECKS;
use list::SidebarRowReveal;
pub(crate) use list::{
    ALL_FOLDERS, ALL_FOLDERS_ROW, FOLDER_LIST, FolderClick, FolderRow, Reach, describe_folder,
    folder_click_at, folder_row_key, names_of, reach_notice, reach_of,
};
use memory::FolderMemory;
pub(crate) use memory::{KEPT_FOLDER_VIEWS, RememberedView};
pub(crate) use nesting::{Crumb, folder_with_those_nested_under_it, folders_above_the_open_folder};
use presence::FolderPresenceChecks;
pub(crate) use readings::KnownReadings;
use saved_views::SavingSchedule;
use switcher::FolderSwitcher;
pub(crate) use switcher::{
    FOLDER_SWITCHER, SwitcherCard, SwitcherStep, switcher_card_key, switcher_card_removal_key,
};

use std::path::PathBuf;

use rune::Waker;

use crate::folder_history::FolderHistory;
use crate::folder_identity::ViewedFolders;
use crate::loader::FolderCovers;

use counts::FolderCounts;
use opening::FolderOpening;
use readings::SessionReadings;

pub(crate) struct FolderList {
    pub(crate) history: FolderHistory,
    folders: Vec<FolderRow>,
    anchor: Option<PathBuf>,
    view_waiting_for_its_drive: Option<ViewedFolders>,
    presence: FolderPresenceChecks,
    switcher: FolderSwitcher,
    opening: FolderOpening,
    counts: FolderCounts,
    open_folder_row_reveal: SidebarRowReveal,
    covers: FolderCovers,
    memory: FolderMemory,
    saving_views: SavingSchedule,
    session_readings: SessionReadings,
}

impl FolderList {
    pub(super) fn new() -> Self {
        Self {
            history: FolderHistory::default(),
            folders: Vec::new(),
            anchor: None,
            view_waiting_for_its_drive: None,
            presence: FolderPresenceChecks::default(),
            switcher: FolderSwitcher::default(),
            opening: FolderOpening::default(),
            counts: FolderCounts::default(),
            open_folder_row_reveal: SidebarRowReveal::Done,
            covers: FolderCovers::default(),
            memory: FolderMemory::default(),
            saving_views: SavingSchedule::default(),
            session_readings: SessionReadings::default(),
        }
    }
}

impl FolderList {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.opening.wake_through(waker.clone());
        self.counts.wake_through(waker.clone());
        self.presence.wake_through(waker);
    }

    #[cfg(test)]
    pub(crate) fn hold_folder_counts(&self) {
        self.counts.hold();
    }

    #[cfg(test)]
    pub(crate) fn release_folder_counts(&self) {
        self.counts.release();
    }
}
