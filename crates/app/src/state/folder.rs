use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rune::{Mods, Tx};

use super::folder_nesting::nested_under_open_ancestors;
use super::order::FolderRanks;
use super::session_readings::KnownReadings;
use super::{Filter, Nesting, Overlay, Placeholders, State, ViewMode};
use crate::error::AppError;
use crate::folder_identity::{FolderSet, ViewedFolders, plain_folder, same_folder};
use crate::library::{self, Item};
use crate::loader::{Loader, indices_of_files};
use crate::settings::{FEWEST_FOLDERS_FOR_ALL, MultipleFolders};

pub(super) const ALL_FOLDERS: &str = "All";
const NOT_CONNECTED: &str = "Not connected";
const CANNOT_BE_READ: &str = "Can't be read";
const FOLDER_NAME_SEPARATOR: &str = ", ";
pub(crate) const FOLDER_LIST: &str = "folder-list";
pub(crate) const ALL_FOLDERS_ROW: &str = "folder-all";

pub(crate) fn folder_row_key(position: usize) -> String {
    format!("folder{position}")
}

#[derive(Debug, Clone)]
pub(crate) struct Folder {
    pub(crate) name: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) members: Vec<PathBuf>,
    pub(crate) missing: Vec<PathBuf>,
    pub(crate) shows_all: bool,
    pub(crate) read_at: SystemTime,
}

impl Default for Folder {
    fn default() -> Self {
        Self {
            name: String::new(),
            path: None,
            members: Vec::new(),
            missing: Vec::new(),
            shows_all: false,
            read_at: SystemTime::now(),
        }
    }
}

impl Folder {
    pub(crate) fn at(path: &Path) -> Self {
        let absolute = canonical(path);
        Self {
            name: library::file_name(&absolute),
            path: Some(absolute.clone()),
            members: vec![absolute],
            ..Self::default()
        }
    }

    fn of_several(rows: &[FolderRow], shows_all: bool) -> Self {
        let name = match shows_all {
            true => ALL_FOLDERS.to_owned(),
            false => names_of(rows),
        };
        Self {
            name,
            members: rows.iter().map(|row| row.path.clone()).collect(),
            shows_all,
            ..Self::default()
        }
    }

    fn missing_from_it(self, missing: Vec<PathBuf>) -> Self {
        Self { missing, ..self }
    }

    pub(crate) fn viewed(&self) -> Option<ViewedFolders> {
        if self.shows_all {
            return Some(ViewedFolders::All);
        }
        let folders = FolderSet::of(self.members.iter().chain(&self.missing).cloned());
        (!folders.is_empty()).then_some(ViewedFolders::These(folders))
    }

    pub(crate) fn holds(&self, folder: &Path) -> bool {
        (self.members.iter()).any(|member| same_folder(member, folder))
    }

    pub(crate) fn is_several(&self) -> bool {
        self.members.len() > 1
    }
}

enum FolderClick {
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

pub(crate) fn reach_of(folder: &Path) -> Reach {
    match (folder.is_dir(), std::fs::read_dir(folder).is_ok()) {
        (false, _) => Reach::NotConnected,
        (true, true) => Reach::Readable,
        (true, false) => Reach::Unreadable,
    }
}

pub(super) fn names_of(rows: &[FolderRow]) -> String {
    (rows.iter().map(|row| row.name.as_str()))
        .collect::<Vec<_>>()
        .join(FOLDER_NAME_SEPARATOR)
}

pub(crate) fn canonical(path: &Path) -> PathBuf {
    photorig_core::path::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

pub(super) fn describe_folder(path: &Path) -> Option<FolderRow> {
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

impl State {
    pub(crate) fn open_folder(&mut self, path: &Path, transaction: &mut Tx) {
        self.view_waiting_for_its_drive = None;
        match self.folder.shows_all && path.is_dir() {
            true => self.join_all(path, transaction),
            false => self.view_only(path, transaction),
        }
    }

    pub(crate) fn view_only(&mut self, path: &Path, transaction: &mut Tx) {
        self.view_waiting_for_its_drive = None;
        if let Err(error) = self.try_open_folder(path, transaction) {
            self.report_problem("Cannot open folder", &error);
        }
    }

    pub(crate) fn open_view(&mut self, viewed: &ViewedFolders, transaction: &mut Tx) {
        self.view_waiting_for_its_drive = None;
        self.show_view(viewed, transaction);
    }

    pub(super) fn show_view(&mut self, viewed: &ViewedFolders, transaction: &mut Tx) {
        if let Err(error) = self.try_open_view(viewed, transaction) {
            self.report_problem("Cannot open folder", &error);
        }
    }

    pub(crate) fn click_folder_row(&mut self, folder: &Path, mods: Mods, transaction: &mut Tx) {
        let Some(position) = self.position_in_sidebar(folder) else {
            return;
        };
        let clicked = self.recent_folders[position].path.clone();
        let out_of_reach = self.recent_folders[position].reach.notice();
        match (FolderClick::with(mods), out_of_reach) {
            (FolderClick::Range, _) => self.view_the_rows_from_the_anchor_to(position, transaction),
            (FolderClick::Toggle | FolderClick::Plain, Some(notice)) => {
                self.show_notice(notice.to_owned());
            }
            (FolderClick::Toggle, None) => {
                self.folder_anchor = Some(clicked.clone());
                self.add_or_remove_from_view(&clicked, transaction);
            }
            (FolderClick::Plain, None) => {
                self.folder_anchor = Some(clicked.clone());
                self.view_only(&clicked, transaction);
            }
        }
    }

    pub(crate) fn view_all_folders(&mut self, transaction: &mut Tx) {
        self.open_view(&ViewedFolders::All, transaction);
    }

    pub(crate) fn lists_the_all_row(&self) -> bool {
        self.recent_folders.len() >= FEWEST_FOLDERS_FOR_ALL
    }

    pub(crate) fn photo_count_of_every_folder(&self) -> Option<usize> {
        match self.folder.shows_all {
            true => Some(self.photos.photo_count()),
            false => (self.recent_folders.iter())
                .map(|row| self.photo_count_of_row(row))
                .sum(),
        }
    }

    pub(crate) fn photo_count_of_row(&self, row: &FolderRow) -> Option<usize> {
        match (self.folder.is_several(), self.folder.holds(&row.path)) {
            (_, false) => row.photo_count,
            (false, true) => Some(self.photos.photo_count()),
            (true, true) => Some(self.photos.counts.photos_in_folder(&row.path)),
        }
    }

    pub(super) fn folder_ranks(&self) -> FolderRanks {
        let grouped = self.settings.general.multiple_folders == MultipleFolders::GroupedByFolder;
        let ranks = FolderRanks::in_sidebar_order(&self.folder.members, grouped);
        if !self.folder.is_several() {
            return ranks;
        }
        (self.ingest.record_of_arrival.iter())
            .filter(|(_, index)| self.photos.placeholders.contains(**index))
            .filter_map(|(&key, &index)| Some((index, self.ingest.arrivals.get(key)?)))
            .fold(ranks, |ranks, (index, arrival)| {
                ranks.with_arrival_in(index, &arrival.destination)
            })
    }

    fn add_or_remove_from_view(&mut self, folder: &Path, transaction: &mut Tx) {
        let viewed = FolderSet::of(self.folder.members.iter().cloned());
        let picked = match viewed.contains(folder) {
            true => viewed.without(folder),
            false => FolderSet::of(viewed.folders().iter().cloned().chain([folder.to_owned()])),
        };
        if picked.is_empty() {
            return;
        }
        self.open_view(&ViewedFolders::These(picked), transaction);
    }

    fn view_the_rows_from_the_anchor_to(&mut self, position: usize, transaction: &mut Tx) {
        let anchor = (self.folder_anchor.as_deref())
            .and_then(|anchor| self.position_in_sidebar(anchor))
            .unwrap_or(position);
        let rows = &self.recent_folders[anchor.min(position)..=anchor.max(position)];
        let available = rows.iter().filter(|row| !row.is_out_of_reach());
        let picked = FolderSet::of(available.map(|row| row.path.clone()));
        if picked.is_empty() {
            return;
        }
        self.open_view(&ViewedFolders::These(picked), transaction);
    }

    fn position_in_sidebar(&self, folder: &Path) -> Option<usize> {
        (self.recent_folders.iter()).position(|row| same_folder(&row.path, folder))
    }

    fn join_all(&mut self, path: &Path, transaction: &mut Tx) {
        self.settings.remember_folder(canonical(path));
        self.save_settings();
        self.refresh_recent_folders();
        self.open_view(&ViewedFolders::All, transaction);
    }

    fn try_open_view(
        &mut self,
        viewed: &ViewedFolders,
        transaction: &mut Tx,
    ) -> Result<(), AppError> {
        if let Some(only) = viewed.single() {
            return self.try_open_folder(only, transaction);
        }
        let (missing_rows, available): (Vec<FolderRow>, Vec<FolderRow>) = self
            .rows_in(viewed)
            .into_iter()
            .partition(|row| row.is_out_of_reach());
        let missing: Vec<PathBuf> = match viewed {
            ViewedFolders::All => Vec::new(),
            ViewedFolders::These(_) => missing_rows.into_iter().map(|row| row.path).collect(),
        };
        match available.as_slice() {
            [] => self.show_empty_library(transaction),
            [only] => self.try_open_folder_missing(&only.path.clone(), missing, transaction)?,
            several => {
                let members: Vec<PathBuf> = several.iter().map(|row| row.path.clone()).collect();
                let items: Arc<[Item]> = library::items_in_folders(&members)?.into();
                let folder = Folder::of_several(several, *viewed == ViewedFolders::All)
                    .missing_from_it(missing);
                self.show_photos(&items, folder, transaction);
            }
        }
        Ok(())
    }

    pub(super) fn rows_in(&self, viewed: &ViewedFolders) -> Vec<FolderRow> {
        (self.recent_folders.iter())
            .filter(|row| match viewed {
                ViewedFolders::All => true,
                ViewedFolders::These(set) => set.contains(&row.path),
            })
            .cloned()
            .collect()
    }

    pub(crate) fn remember_current_folder(&mut self) {
        if let Some(viewed) = self.folder.viewed() {
            match viewed.single() {
                Some(folder) => self.settings.remember_folder(folder.to_owned()),
                None => self.settings.remember_view(viewed),
            }
            self.save_settings();
        }
        self.refresh_recent_folders();
    }

    pub(crate) fn refresh_recent_folders(&mut self) {
        let listed = self.rows_of_the_listed_folders();
        self.recent_folders = nested_under_open_ancestors(listed);
        self.cancel_scans_of_unlisted_folders();
    }

    pub(super) fn list_recent_folders_without_recounting(&mut self, newly_counted: Vec<FolderRow>) {
        self.remember_counts_of(&newly_counted);
        let mut counted: HashMap<PathBuf, FolderRow> = std::mem::take(&mut self.recent_folders)
            .into_iter()
            .chain(newly_counted)
            .map(|row| (row.path.clone(), row))
            .collect();
        let listed = (self.settings.recent_folders.iter())
            .filter_map(|path| counted.remove(path))
            .collect();
        self.recent_folders = nested_under_open_ancestors(listed);
    }

    pub(crate) fn reopen_last_folder(&mut self, transaction: &mut Tx) -> bool {
        self.refresh_recent_folders();
        let Some(wanted) = self.settings.view_to_reopen() else {
            return false;
        };
        if self.can_open(&wanted) {
            self.open_view(&wanted, transaction);
            return true;
        }
        let opened_a_stand_in = self.fall_back_to_the_most_recent_available_view(transaction);
        self.view_waiting_for_its_drive = Some(wanted);
        opened_a_stand_in
    }

    pub(crate) fn library_is_empty(&self) -> bool {
        self.folder.members.is_empty() && !self.photos.shows_sample_content
    }

    pub(crate) fn close_open_folder(&mut self, transaction: &mut Tx) {
        if self.folder.shows_all {
            self.ask_to_close_all();
            return;
        }
        match self.folder.members.is_empty() {
            false => self.close_folders(&self.folder.members.clone(), transaction),
            true if self.photos.shows_sample_content => {
                let successors = self.views_to_open_after_closing(&[]);
                self.open_the_first_still_listed(&successors, transaction);
            }
            true => {}
        }
    }

    pub(crate) fn ask_to_close_all(&mut self) {
        self.close_folder_menu();
        self.overlay = Overlay::ConfirmCloseAll;
    }

    pub(crate) fn listed_folder_count(&self) -> usize {
        self.recent_folders.len()
    }

    pub(crate) fn close_all_folders(&mut self, transaction: &mut Tx) {
        self.view_waiting_for_its_drive = None;
        self.close_overlay();
        self.remember_and_save_the_folder_views();
        self.take_every_folder_off_the_list();
        self.show_empty_library(transaction);
    }

    fn take_every_folder_off_the_list(&mut self) {
        let listed: Vec<PathBuf> = (self.recent_folders.iter())
            .map(|row| row.path.clone())
            .collect();
        for folder in &listed {
            self.settings.forget_folder(folder);
            self.session_readings.forget(folder);
        }
        self.save_settings();
        self.refresh_recent_folders();
    }

    pub(crate) fn close_folder(&mut self, closed: &Path, transaction: &mut Tx) {
        self.close_folders(&[closed.to_owned()], transaction);
    }

    pub(super) fn close_folders(&mut self, closed: &[PathBuf], transaction: &mut Tx) {
        self.view_waiting_for_its_drive = None;
        let is_closed = |folder: &Path| closed.iter().any(|gone| same_folder(gone, folder));
        let remaining: Vec<PathBuf> = (self.folder.members.iter())
            .filter(|member| !is_closed(member))
            .cloned()
            .collect();
        let touches_the_view = remaining.len() < self.folder.members.len();
        let successors = self.views_to_open_after_closing(closed);
        self.remember_view_of_the_open_folder();
        for folder in closed {
            self.settings.forget_folder(folder);
            self.session_readings.forget(folder);
        }
        self.save_the_folder_views();
        self.save_settings();
        self.refresh_recent_folders();
        if !touches_the_view {
            return;
        }
        match (self.folder.shows_all, remaining.is_empty()) {
            (true, _) => self.view_all_folders(transaction),
            (false, true) => self.open_the_first_still_listed(&successors, transaction),
            (false, false) => {
                let rest = ViewedFolders::These(FolderSet::of(remaining));
                self.carry_the_view_over_to(&rest);
                self.open_view(&rest, transaction);
            }
        }
    }

    fn views_to_open_after_closing(&self, closed: &[PathBuf]) -> Vec<ViewedFolders> {
        let current = self.folder.viewed();
        (self.settings.views_most_recently_opened_first().into_iter())
            .filter(|viewed| Some(viewed) != current.as_ref())
            .filter(|viewed| !closed.iter().any(|folder| viewed.involves(folder)))
            .collect()
    }

    fn open_the_first_still_listed(&mut self, candidates: &[ViewedFolders], transaction: &mut Tx) {
        let still_listed = candidates.iter().find(|viewed| self.can_open(viewed));
        match still_listed.cloned() {
            Some(viewed) => self.open_view(&viewed, transaction),
            None => self.show_empty_library(transaction),
        }
    }

    pub(super) fn can_open(&self, viewed: &ViewedFolders) -> bool {
        let listed: Vec<&FolderRow> = match viewed {
            ViewedFolders::All if !self.lists_the_all_row() => return false,
            ViewedFolders::All => self.recent_folders.iter().collect(),
            ViewedFolders::These(set) => {
                let rows: Vec<&FolderRow> = (set.folders().iter())
                    .filter_map(|folder| self.position_in_sidebar(folder))
                    .map(|position| &self.recent_folders[position])
                    .collect();
                if rows.len() < set.folders().len() || set.is_empty() {
                    return false;
                }
                rows
            }
        };
        listed.iter().any(|row| !row.is_out_of_reach())
    }

    pub(super) fn show_empty_library(&mut self, transaction: &mut Tx) {
        let no_photos: Arc<[Item]> = Vec::new().into();
        self.show_photos(&no_photos, Folder::default(), transaction);
    }

    pub(super) fn try_open_folder(
        &mut self,
        path: &Path,
        transaction: &mut Tx,
    ) -> Result<(), AppError> {
        self.try_open_folder_missing(path, Vec::new(), transaction)
    }

    fn try_open_folder_missing(
        &mut self,
        path: &Path,
        missing: Vec<PathBuf>,
        transaction: &mut Tx,
    ) -> Result<(), AppError> {
        let folder = canonical(path);
        let items: Arc<[Item]> = library::items_in_folder(&folder)?.into();
        self.show_photos(
            &items,
            Folder::at(&folder).missing_from_it(missing),
            transaction,
        );
        Ok(())
    }

    fn show_photos(&mut self, items: &Arc<[Item]>, folder: Folder, transaction: &mut Tx) {
        self.remember_view_of_the_open_folder();
        self.save_the_folder_views();
        self.forget_metadata_of_the_open_folder();
        self.move_the_open_folder_readings_into_the_session();
        let mut known = self.take_what_was_read_of(&folder.members, items);
        self.folder = folder;
        self.replace_photos(items, &mut known);
        self.forget_upload_marks_of_photos_gone_from_the_open_folders();
        self.remember_current_folder();
        self.read_metadata_of_the_new_photos(&mut known);
        self.check_what_changed_while_away(items, known);
        self.show_arrivals_of_the_open_folder(transaction);
        self.apply_loader_events(transaction);
        transaction.scroll_to_instant("grid", 0.0, 0.0);
        self.restore_view_of_the_open_folder(transaction);
        self.open_folder_row_reveal = SidebarRowReveal::Now;
    }

    pub(crate) fn reveal_the_open_folder_in_the_sidebar_once(&mut self, transaction: &mut Tx) {
        let next = match self.open_folder_row_reveal {
            SidebarRowReveal::Now => SidebarRowReveal::AgainOnceEveryCaptureFactIsRead,
            SidebarRowReveal::AgainOnceEveryCaptureFactIsRead
                if self.photos.has_read_every_capture_fact() =>
            {
                SidebarRowReveal::Done
            }
            SidebarRowReveal::AgainOnceEveryCaptureFactIsRead | SidebarRowReveal::Done => return,
        };
        self.open_folder_row_reveal = next;
        if let Some(row) = self.sidebar_row_of_the_open_folder() {
            transaction.scroll_into_view_in(FOLDER_LIST, row);
        }
    }

    fn sidebar_row_of_the_open_folder(&self) -> Option<String> {
        if self.folder.shows_all {
            return Some(ALL_FOLDERS_ROW.to_owned());
        }
        let position = (self.recent_folders.iter()).position(|row| self.folder.holds(&row.path))?;
        Some(folder_row_key(position))
    }

    fn forget_upload_marks_of_photos_gone_from_the_open_folders(&mut self) {
        let listed: HashSet<&Path> = (self.photos.records.iter())
            .map(|record| record.path.as_path())
            .collect();
        for folder in &self.folder.members {
            (self.uploads).forget_marks_of_photos_gone_from(folder, |photo| listed.contains(photo));
        }
    }

    fn read_metadata_of_the_new_photos(&mut self, known: &mut KnownReadings) {
        let photos_to_scan = (self.photos.records.iter().enumerate())
            .filter(|(index, _)| !known.knows(*index))
            .map(|(_, record)| (record.id, record.path.clone()))
            .collect();
        self.read_metadata_from_files_of(photos_to_scan);
        self.show_known_fields(known);
        if let Some(waker) = self.waker.clone() {
            self.connect_metadata_waker(waker);
        }
        self.apply_metadata_settings();
        self.show_current_photo_in_inspector();
    }

    fn replace_photos(&mut self, items: &Arc<[Item]>, known: &mut KnownReadings) {
        let facts_to_read: Vec<usize> = (indices_of_files(items).into_iter())
            .filter(|&index| !known.knows(index))
            .collect();
        self.photos.facts_awaited = facts_to_read.len();
        let loader = Loader::reading_facts_of(
            items.clone(),
            self.loader.decodes_inline(),
            facts_to_read,
            &self.facts_gate,
        );
        if let Some(waker) = &self.waker {
            loader.set_waker(waker.clone());
        }
        self.loader = Arc::new(loader);
        self.pending_view = None;
        self.refresh.cancel();
        self.away_check.cancel();
        self.photos.records = super::photos::unculled_records(items);
        self.thumbnails = Default::default();
        self.loupe.images.clear();
        self.photos.orientations.clear();
        self.photos.crops.clear();
        self.compare_panes.clear();
        self.photos.placeholders = Placeholders::default();
        self.ingest.unbind_arrivals();
        self.photos.shows_sample_content = false;
        self.view_mode = ViewMode::Grid;
        self.filter = Filter::default();
        self.search = Default::default();
        self.grid.scroll_offset.set(0.0);
        self.grid.visible_positions = self.same_span_from_the_top(self.photos.records.len());
        self.photos.show_known_facts_and_marks(known);
        self.start_at_first_photo();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::five_column_state;

    fn state_between_its_two_reveals(facts_awaited: usize, marks_loaded: bool) -> State {
        let mut state = five_column_state(3);
        state.open_folder_row_reveal = SidebarRowReveal::AgainOnceEveryCaptureFactIsRead;
        state.photos.facts_awaited = facts_awaited;
        state.photos.marks_loaded = marks_loaded;
        state
    }

    #[test]
    fn the_second_reveal_comes_once_every_capture_fact_is_read_without_waiting_for_marks() {
        let mut state = state_between_its_two_reveals(0, false);

        state.reveal_the_open_folder_in_the_sidebar_once(&mut Tx::default());

        assert_eq!(state.open_folder_row_reveal, SidebarRowReveal::Done);
    }

    #[test]
    fn the_second_reveal_waits_while_capture_facts_are_still_arriving() {
        let mut state = state_between_its_two_reveals(2, true);

        state.reveal_the_open_folder_in_the_sidebar_once(&mut Tx::default());

        assert_eq!(
            state.open_folder_row_reveal,
            SidebarRowReveal::AgainOnceEveryCaptureFactIsRead
        );
    }
}
