use std::path::PathBuf;

use crate::folder_identity::ViewedFolders;
use crate::loader::FolderCovers;

use super::FolderRow;
use super::folder::SidebarRowReveal;
use super::folder_counts::FolderCounts;
use super::folder_memory::FolderMemory;
use super::folder_opening::FolderOpening;
use super::folder_switcher::FolderSwitcher;
use super::missing_folders::FolderPresenceChecks;
use super::saved_folder_views::SavingSchedule;
use super::session_readings::SessionReadings;

pub(crate) struct FolderList {
    pub(crate) recent_folders: Vec<FolderRow>,
    pub(crate) folder_anchor: Option<PathBuf>,
    pub(crate) view_waiting_for_its_drive: Option<ViewedFolders>,
    pub(crate) folder_presence: FolderPresenceChecks,
    pub(crate) folder_switcher: FolderSwitcher,
    pub(crate) folder_opening: FolderOpening,
    pub(crate) folder_counts: FolderCounts,
    pub(super) open_folder_row_reveal: SidebarRowReveal,
    pub(crate) folder_covers: FolderCovers,
    pub(super) folder_memory: FolderMemory,
    pub(super) saving_folder_views: SavingSchedule,
    pub(super) session_readings: SessionReadings,
}

impl FolderList {
    pub(super) fn new() -> Self {
        Self {
            recent_folders: Vec::new(),
            folder_anchor: None,
            view_waiting_for_its_drive: None,
            folder_presence: FolderPresenceChecks::default(),
            folder_switcher: FolderSwitcher::default(),
            folder_opening: FolderOpening::default(),
            folder_counts: FolderCounts::default(),
            open_folder_row_reveal: SidebarRowReveal::Done,
            folder_covers: FolderCovers::default(),
            folder_memory: FolderMemory::default(),
            saving_folder_views: SavingSchedule::default(),
            session_readings: SessionReadings::default(),
        }
    }
}
