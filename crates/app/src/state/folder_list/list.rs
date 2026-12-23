use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::Mods;

use super::FolderList;
use super::nesting::{Nesting, nested_under_open_ancestors};
use crate::folder_identity::{ViewedFolders, plain_folder, same_folder};
use crate::library;
use crate::settings::FEWEST_FOLDERS_FOR_ALL;

pub(crate) const ALL_FOLDERS: &str = "All";
const NOT_CONNECTED: &str = "Not connected";
const CANNOT_BE_READ: &str = "Can't be read";
const FOLDER_NAME_SEPARATOR: &str = ", ";
pub(crate) const FOLDER_LIST: &str = "folder-list";
pub(crate) const ALL_FOLDERS_ROW: &str = "folder-all";

pub(crate) fn folder_row_key(position: usize) -> String {
    format!("folder{position}")
}

pub(crate) enum FolderClick {
    Plain,
    Toggle,
    Range,
}

impl FolderClick {
    fn with(mods: Mods) -> Self {
        match (mods.shift, mods.cmd) {
            (true, _) => FolderClick::Range,
            (false, true) => FolderClick::Toggle,
            (false, false) => FolderClick::Plain,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FolderRow {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) photo_count: Option<usize>,
    pub(crate) nesting: Option<Nesting>,
    pub(crate) reach: Reach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SidebarRowReveal {
    Now,
    AgainOnceEveryCaptureFactIsRead,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    Readable,
    NotConnected,
    Unreadable,
}

impl Reach {
    fn notice(self) -> Option<&'static str> {
        match self {
            Reach::Readable => None,
            Reach::NotConnected => Some(NOT_CONNECTED),
            Reach::Unreadable => Some(CANNOT_BE_READ),
        }
    }
}

impl FolderRow {
    pub(crate) fn is_out_of_reach(&self) -> bool {
        self.reach != Reach::Readable
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static REACH_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn reach_of(folder: &Path) -> Reach {
    #[cfg(test)]
    REACH_CHECKS.set(REACH_CHECKS.get() + 1);
    match (folder.is_dir(), std::fs::read_dir(folder).is_ok()) {
        (false, _) => Reach::NotConnected,
        (true, true) => Reach::Readable,
        (true, false) => Reach::Unreadable,
    }
}

pub(crate) fn names_of(rows: &[FolderRow]) -> String {
    (rows.iter().map(|row| row.name.as_str()))
        .collect::<Vec<_>>()
        .join(FOLDER_NAME_SEPARATOR)
}

pub(crate) fn describe_folder(path: &Path) -> Option<FolderRow> {
    let path = plain_folder(path);
    let photo_count = library::photo_count_in_folder(&path).ok()?;
    Some(FolderRow {
        name: library::file_name(&path),
        path,
        photo_count: Some(photo_count),
        nesting: None,
        reach: Reach::Readable,
    })
}

pub(crate) fn folder_click_at(mods: Mods) -> FolderClick {
    FolderClick::with(mods)
}

pub(crate) fn reach_notice(reach: Reach) -> Option<&'static str> {
    reach.notice()
}

impl FolderList {
    pub(crate) fn rows(&self) -> &[FolderRow] {
        &self.folders
    }

    pub(crate) fn row_at(&self, position: usize) -> Option<&FolderRow> {
        self.folders.get(position)
    }

    pub(crate) fn position_of(&self, folder: &Path) -> Option<usize> {
        (self.folders.iter()).position(|row| same_folder(&row.path, folder))
    }

    pub(crate) fn listed_folder_count(&self) -> usize {
        self.folders.len()
    }

    pub(crate) fn lists_the_all_row(&self) -> bool {
        self.folders.len() >= FEWEST_FOLDERS_FOR_ALL
    }

    pub(in crate::state) fn rows_in(&self, viewed: &ViewedFolders) -> Vec<FolderRow> {
        (self.folders.iter())
            .filter(|row| match viewed {
                ViewedFolders::All => true,
                ViewedFolders::These(set) => set.contains(&row.path),
            })
            .cloned()
            .collect()
    }

    pub(in crate::state) fn can_open(&self, viewed: &ViewedFolders) -> bool {
        let listed: Vec<&FolderRow> = match viewed {
            ViewedFolders::All if !self.lists_the_all_row() => return false,
            ViewedFolders::All => self.folders.iter().collect(),
            ViewedFolders::These(set) => {
                let rows: Vec<&FolderRow> = (set.folders().iter())
                    .filter_map(|folder| self.position_of(folder))
                    .map(|position| &self.folders[position])
                    .collect();
                if rows.len() < set.folders().len() || set.is_empty() {
                    return false;
                }
                rows
            }
        };
        listed.iter().any(|row| !row.is_out_of_reach())
    }

    pub(in crate::state) fn remember_the_click_anchor(&mut self, folder: &Path) {
        self.anchor = Some(folder.to_owned());
    }

    pub(in crate::state) fn rows_from_the_anchor_to(&self, position: usize) -> &[FolderRow] {
        let anchor = self
            .anchor
            .as_deref()
            .and_then(|anchor| self.position_of(anchor))
            .unwrap_or(position);
        &self.folders[anchor.min(position)..=anchor.max(position)]
    }

    pub(in crate::state) fn wait_for_its_drive(&mut self, viewed: ViewedFolders) {
        self.view_waiting_for_its_drive = Some(viewed);
    }

    pub(in crate::state) fn stop_waiting_for_its_drive(&mut self) {
        self.view_waiting_for_its_drive = None;
    }

    pub(in crate::state) fn take_the_waiting_view_if_it_can_open(
        &mut self,
    ) -> Option<ViewedFolders> {
        let waiting = self.view_waiting_for_its_drive.as_ref()?;
        if !self.can_open(waiting) {
            return None;
        }
        self.view_waiting_for_its_drive.take()
    }

    pub(in crate::state) fn show_the_listed_folders(&mut self, listed: Vec<FolderRow>) {
        self.folders = nested_under_open_ancestors(listed);
    }

    pub(in crate::state) fn list_recent_folders_without_recounting(
        &mut self,
        newly_counted: Vec<FolderRow>,
        listed_paths: &[PathBuf],
    ) {
        self.counts.remember_counted_rows(&newly_counted);
        let mut counted: HashMap<PathBuf, FolderRow> = std::mem::take(&mut self.folders)
            .into_iter()
            .chain(newly_counted)
            .map(|row| (row.path.clone(), row))
            .collect();
        let listed = (listed_paths.iter())
            .filter_map(|path| counted.remove(path))
            .collect();
        self.folders = nested_under_open_ancestors(listed);
    }

    pub(in crate::state) fn show_the_open_folder_row(&mut self) {
        self.open_folder_row_reveal = SidebarRowReveal::Now;
    }

    pub(in crate::state) fn try_reveal_the_open_folder_row(
        &mut self,
        every_capture_fact_read: bool,
    ) -> bool {
        let next = match self.open_folder_row_reveal {
            SidebarRowReveal::Now => SidebarRowReveal::AgainOnceEveryCaptureFactIsRead,
            SidebarRowReveal::AgainOnceEveryCaptureFactIsRead if every_capture_fact_read => {
                SidebarRowReveal::Done
            }
            SidebarRowReveal::AgainOnceEveryCaptureFactIsRead | SidebarRowReveal::Done => {
                return false;
            }
        };
        self.open_folder_row_reveal = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use rune::Tx;

    use super::SidebarRowReveal;
    use crate::state::State;
    use crate::state::tests::five_column_state;

    fn state_between_its_two_reveals(facts_awaited: usize, marks_loaded: bool) -> State {
        let mut state = five_column_state(3);
        state.folder_list.open_folder_row_reveal =
            SidebarRowReveal::AgainOnceEveryCaptureFactIsRead;
        state
            .photos
            .stage_awaited_readings(facts_awaited, marks_loaded);
        state
    }

    #[test]
    fn the_second_reveal_comes_once_every_capture_fact_is_read_without_waiting_for_marks() {
        let mut state = state_between_its_two_reveals(0, false);

        state.reveal_the_open_folder_in_the_sidebar_once(&mut Tx::default());

        assert_eq!(
            state.folder_list.open_folder_row_reveal,
            SidebarRowReveal::Done
        );
    }

    #[test]
    fn the_second_reveal_waits_while_capture_facts_are_still_arriving() {
        let mut state = state_between_its_two_reveals(2, true);

        state.reveal_the_open_folder_in_the_sidebar_once(&mut Tx::default());

        assert_eq!(
            state.folder_list.open_folder_row_reveal,
            SidebarRowReveal::AgainOnceEveryCaptureFactIsRead
        );
    }
}
