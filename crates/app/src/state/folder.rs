use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rune::{Mods, Tx};

use super::browsing::FolderRanks;
use super::folder_list::KnownReadings;
use super::folder_list::{
    ALL_FOLDERS, ALL_FOLDERS_ROW, FOLDER_LIST, FolderClick, FolderList, FolderRow, Reach,
    folder_click_at, folder_row_key, names_of, reach_notice,
};
use super::folder_listing::ListingTarget;
use super::{Overlay, Photos, State};
use crate::error::AppError;
use crate::folder_identity::{FolderSet, ViewedFolders, same_folder};
use crate::library::{self, FilesNotShown, Item};
use crate::loader::{Loader, indices_of_files};
use crate::settings::MultipleFolders;

#[derive(Debug, Clone)]
pub(crate) struct Folder {
    pub(crate) name: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) members: Vec<PathBuf>,
    pub(crate) missing: Vec<PathBuf>,
    pub(crate) shows_all: bool,
    pub(crate) read_at: SystemTime,
    pub(crate) files_not_shown: FilesNotShown,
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
            files_not_shown: FilesNotShown::default(),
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

    pub(super) fn missing_from_it(self, missing: Vec<PathBuf>) -> Self {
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

pub(crate) fn canonical(path: &Path) -> PathBuf {
    photorig_core::path::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

pub(crate) fn library_is_empty(folder: &Folder, photos: &Photos) -> bool {
    folder.members.is_empty() && !photos.shows_sample_content()
}

pub(crate) fn photo_count_of_every_folder(
    folder: &Folder,
    folder_list: &FolderList,
    photos: &Photos,
) -> Option<usize> {
    match folder.shows_all {
        true => Some(photos.photo_count()),
        false => (folder_list.rows().iter())
            .map(|row| photo_count_of_row(folder, row, photos))
            .sum(),
    }
}

pub(crate) fn photo_count_of_row(
    folder: &Folder,
    row: &FolderRow,
    photos: &Photos,
) -> Option<usize> {
    match (folder.is_several(), folder.holds(&row.path)) {
        (_, false) => row.photo_count,
        (false, true) => Some(photos.photo_count()),
        (true, true) => Some(photos.counts().photos_in_folder(&row.path)),
    }
}

impl State {
    pub(crate) fn open_folder(&mut self, path: &Path, transaction: &mut Tx) {
        self.folder_list.stop_waiting_for_its_drive();
        match self.folder.shows_all && path.is_dir() {
            true => self.join_all(path, transaction),
            false => self.view_only(path, transaction),
        }
    }

    pub(crate) fn view_only(&mut self, path: &Path, transaction: &mut Tx) {
        self.folder_list.stop_waiting_for_its_drive();
        if let Err(error) = self.try_open_folder(path, transaction) {
            self.notices.report_problem("Cannot open folder", &error);
        }
    }

    pub(crate) fn open_view(&mut self, viewed: &ViewedFolders, transaction: &mut Tx) {
        self.folder_list.stop_waiting_for_its_drive();
        self.show_view(viewed, transaction);
    }

    pub(super) fn show_view(&mut self, viewed: &ViewedFolders, transaction: &mut Tx) {
        if let Err(error) = self.try_open_view(viewed, transaction) {
            self.notices.report_problem("Cannot open folder", &error);
        }
    }

    pub(crate) fn click_folder_row(&mut self, folder: &Path, mods: Mods, transaction: &mut Tx) {
        let Some(position) = self.folder_list.position_of(folder) else {
            return;
        };
        let Some(row) = self.folder_list.row_at(position) else {
            return;
        };
        let clicked = row.path.clone();
        let out_of_reach = reach_notice(row.reach);
        match (folder_click_at(mods), out_of_reach) {
            (FolderClick::Range, _) => self.view_the_rows_from_the_anchor_to(position, transaction),
            (FolderClick::Toggle | FolderClick::Plain, Some(notice)) => {
                self.notices.show_notice(notice.to_owned());
            }
            (FolderClick::Toggle, None) => {
                self.folder_list.remember_the_click_anchor(&clicked);
                self.add_or_remove_from_view(&clicked, transaction);
            }
            (FolderClick::Plain, None) => {
                self.folder_list.remember_the_click_anchor(&clicked);
                self.view_only(&clicked, transaction);
            }
        }
    }

    pub(crate) fn view_all_folders(&mut self, transaction: &mut Tx) {
        self.open_view(&ViewedFolders::All, transaction);
    }

    #[cfg(test)]
    pub(crate) fn photo_count_of_every_folder(&self) -> Option<usize> {
        photo_count_of_every_folder(&self.folder, &self.folder_list, &self.photos)
    }

    pub(super) fn folder_ranks(&self) -> FolderRanks {
        let grouped = self.settings.general.multiple_folders == MultipleFolders::GroupedByFolder;
        let ranks = FolderRanks::in_sidebar_order(&self.folder.members, grouped);
        if !self.folder.is_several() {
            return ranks;
        }
        (self.ingest.record_of_arrival.iter())
            .filter(|(_, index)| self.photos.placeholders().contains(**index))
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
        let rows = self.folder_list.rows_from_the_anchor_to(position);
        let available = rows.iter().filter(|row| !row.is_out_of_reach());
        let picked = FolderSet::of(available.map(|row| row.path.clone()));
        if picked.is_empty() {
            return;
        }
        self.open_view(&ViewedFolders::These(picked), transaction);
    }

    fn join_all(&mut self, path: &Path, transaction: &mut Tx) {
        self.folder_list.history.remember_folder(canonical(path));
        self.save_folder_history();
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
            .folder_list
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
                let folder = Folder::of_several(several, *viewed == ViewedFolders::All)
                    .missing_from_it(missing);
                self.show_listing_of(ListingTarget::Several(folder), transaction)?;
            }
        }
        Ok(())
    }

    pub(crate) fn remember_current_folder(&mut self) {
        if let Some(viewed) = self.folder.viewed() {
            match viewed.single() {
                Some(folder) => self.folder_list.history.remember_folder(folder.to_owned()),
                None => self.folder_list.history.remember_view(viewed),
            }
            self.save_folder_history();
        }
        self.refresh_recent_folders();
    }

    pub(crate) fn refresh_recent_folders(&mut self) {
        let counts_inline = self.loader.decodes_inline();
        let listed = self.folder_list.rows_of_listed_folders(counts_inline);
        self.folder_list.show_the_listed_folders(listed);
        self.cancel_scans_of_unlisted_folders();
    }

    pub(crate) fn probe_and_refresh_recent_folders(&mut self) {
        self.folder_list.probe_listed_folders_for_changed_reach();
        self.refresh_recent_folders();
    }

    pub(crate) fn reopen_last_folder(&mut self, transaction: &mut Tx) -> bool {
        self.refresh_recent_folders();
        let Some(wanted) = self.folder_list.history.view_to_reopen() else {
            return false;
        };
        if self.folder_list.can_open(&wanted) {
            self.open_view(&wanted, transaction);
            return true;
        }
        let opened_a_stand_in = self.fall_back_to_the_most_recent_available_view(transaction);
        self.folder_list.wait_for_its_drive(wanted);
        opened_a_stand_in
    }

    pub(crate) fn library_is_empty(&self) -> bool {
        library_is_empty(&self.folder, &self.photos)
    }

    pub(crate) fn close_open_folder(&mut self, transaction: &mut Tx) {
        if self.folder.shows_all {
            self.ask_to_close_all();
            return;
        }
        match self.folder.members.is_empty() {
            false => self.close_folders(&self.folder.members.clone(), transaction),
            true if self.photos.shows_sample_content() => {
                let successors = self.views_to_open_after_closing(&[]);
                self.open_the_first_still_listed(&successors, transaction);
            }
            true => {}
        }
    }

    pub(crate) fn ask_to_close_all(&mut self) {
        self.menus.close_folder_menu();
        self.overlay.top = Overlay::ConfirmCloseAll;
    }

    pub(crate) fn close_all_folders(&mut self, transaction: &mut Tx) {
        self.folder_list.stop_waiting_for_its_drive();
        self.close_overlay();
        self.remember_and_save_the_folder_views();
        self.take_every_folder_off_the_list();
        self.show_empty_library(transaction);
    }

    fn take_every_folder_off_the_list(&mut self) {
        let listed: Vec<PathBuf> = (self.folder_list.rows().iter())
            .map(|row| row.path.clone())
            .collect();
        for folder in &listed {
            self.folder_list.history.forget_folder(folder);
            self.folder_list.forget_the_readings_of(folder);
        }
        self.save_folder_history();
        self.refresh_recent_folders();
    }

    pub(crate) fn close_folder(&mut self, closed: &Path, transaction: &mut Tx) {
        self.close_folders(&[closed.to_owned()], transaction);
    }

    pub(super) fn close_folders(&mut self, closed: &[PathBuf], transaction: &mut Tx) {
        self.folder_list.stop_waiting_for_its_drive();
        let is_closed = |folder: &Path| closed.iter().any(|gone| same_folder(gone, folder));
        let remaining: Vec<PathBuf> = (self.folder.members.iter())
            .filter(|member| !is_closed(member))
            .cloned()
            .collect();
        let touches_the_view = remaining.len() < self.folder.members.len();
        let successors = self.views_to_open_after_closing(closed);
        let gave_up_a_listing = self
            .folder_listing
            .stop_awaiting_listings_that_involve(closed);
        self.remember_view_of_the_open_folder();
        for folder in closed {
            self.folder_list.history.forget_folder(folder);
            self.folder_list.forget_the_readings_of(folder);
        }
        self.save_the_folder_views();
        self.save_folder_history();
        self.refresh_recent_folders();
        if !touches_the_view {
            if gave_up_a_listing {
                self.leave_the_shown_view_if_any_of_it_is_gone(transaction);
            }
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
        let history = &self.folder_list.history;
        (history.views_most_recently_opened_first().into_iter())
            .filter(|viewed| Some(viewed) != current.as_ref())
            .filter(|viewed| !closed.iter().any(|folder| viewed.involves(folder)))
            .collect()
    }

    fn open_the_first_still_listed(&mut self, candidates: &[ViewedFolders], transaction: &mut Tx) {
        let still_listed = candidates
            .iter()
            .find(|viewed| self.folder_list.can_open(viewed));
        match still_listed.cloned() {
            Some(viewed) => self.open_view(&viewed, transaction),
            None => self.show_empty_library(transaction),
        }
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
        let target = ListingTarget::Folder {
            path: path.to_owned(),
            missing,
        };
        self.show_listing_of(target, transaction)
    }

    pub(super) fn show_photos(
        &mut self,
        items: &Arc<[Item]>,
        folder: Folder,
        transaction: &mut Tx,
    ) {
        self.folder_listing.stop_awaiting();
        self.remember_view_of_the_open_folder();
        self.save_the_folder_views();
        self.forget_metadata_of_the_open_folder();
        self.move_the_open_folder_readings_into_the_session();
        let mut known = self
            .folder_list
            .take_what_was_read_of(&folder.members, items);
        self.folder = folder;
        self.replace_photos(items, &mut known);
        self.forget_upload_marks_of_photos_gone_from_the_open_folders();
        self.note_the_open_folders_are_readable();
        self.remember_current_folder();
        let saves_flushed = self.read_metadata_of_the_new_photos(&mut known);
        self.check_what_changed_while_away(items, known, saves_flushed);
        self.show_arrivals_of_the_open_folder(transaction);
        self.apply_loader_events(transaction);
        transaction.scroll_to_instant("grid", 0.0, 0.0);
        self.restore_view_of_the_open_folder(transaction);
        self.folder_list.show_the_open_folder_row();
    }

    fn note_the_open_folders_are_readable(&mut self) {
        for folder in &self.folder.members {
            self.folder_list.note_reach_of(folder, Reach::Readable);
        }
    }

    pub(crate) fn reveal_the_open_folder_in_the_sidebar_once(&mut self, transaction: &mut Tx) {
        let every_capture_fact_read = self.photos.has_read_every_capture_fact();
        if !self
            .folder_list
            .try_reveal_the_open_folder_row(every_capture_fact_read)
        {
            return;
        }
        if let Some(row) = self.sidebar_row_of_the_open_folder() {
            transaction.scroll_into_view_in(FOLDER_LIST, row);
        }
    }

    fn sidebar_row_of_the_open_folder(&self) -> Option<String> {
        if self.folder.shows_all {
            return Some(ALL_FOLDERS_ROW.to_owned());
        }
        let position =
            (self.folder_list.rows().iter()).position(|row| self.folder.holds(&row.path))?;
        Some(folder_row_key(position))
    }

    fn forget_upload_marks_of_photos_gone_from_the_open_folders(&mut self) {
        let listed: HashSet<&Path> = (self.photos.records().iter())
            .map(|record| record.path.as_path())
            .collect();
        for folder in &self.folder.members {
            (self.uploads)
                .marks
                .forget_marks_of_photos_gone_from(folder, |photo| listed.contains(photo));
        }
    }

    fn read_metadata_of_the_new_photos(
        &mut self,
        known: &mut KnownReadings,
    ) -> crate::metadata::SaveFence {
        let photos_to_scan = (self.photos.records().iter().enumerate())
            .filter(|(index, _)| !known.knows_marks_of(*index))
            .map(|(_, record)| (record.id, record.path.clone()))
            .collect();
        let saves_flushed = self.read_metadata_from_files_of(photos_to_scan);
        self.show_known_fields(known);
        if let Some(waker) = self.waker.clone() {
            self.connect_metadata_waker(waker);
        }
        self.apply_metadata_settings();
        self.show_current_photo_in_inspector();
        saves_flushed
    }

    fn replace_photos(&mut self, items: &Arc<[Item]>, known: &mut KnownReadings) {
        let facts_to_read: Vec<usize> = (indices_of_files(items).into_iter())
            .filter(|&index| !known.knows_facts_of(index))
            .collect();
        let facts_awaited = facts_to_read.len();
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
        self.refresh.cancel();
        self.away_check.cancel();
        self.photos.replace_with(items, facts_awaited);
        self.thumbnails = Default::default();
        self.loupe.images.clear();
        self.ingest.unbind_arrivals();
        self.browsing
            .start_on_another_folder(self.photos.image_count());
        self.photos.show_known_facts_and_marks(known);
        self.start_at_first_photo();
    }
}
