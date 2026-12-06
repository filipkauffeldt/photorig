use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rune::Tx;

use super::folder_nesting::nested_under_open_ancestors;
use super::session_readings::KnownReadings;
use super::{Filter, Nesting, Placeholders, State, ViewMode, unculled_records};
use crate::error::AppError;
use crate::folder_identity::{plain_folder, same_folder};
use crate::library::{self, Item};
use crate::loader::{Loader, indices_of_files};

#[derive(Debug, Clone)]
pub(crate) struct Folder {
    pub(crate) name: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) read_at: SystemTime,
}

impl Default for Folder {
    fn default() -> Self {
        Self {
            name: String::new(),
            path: None,
            read_at: SystemTime::now(),
        }
    }
}

impl Folder {
    pub(crate) fn at(path: &Path) -> Self {
        let absolute = canonical(path);
        Self {
            name: library::file_name(&absolute),
            path: Some(absolute),
            read_at: SystemTime::now(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FolderRow {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) photo_count: usize,
    pub(crate) nesting: Option<Nesting>,
}

pub(crate) fn canonical(path: &Path) -> PathBuf {
    cull_core::path::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

pub(super) fn describe_folder(path: &Path) -> Option<FolderRow> {
    let path = plain_folder(path);
    let photo_count = library::items_in_folder(&path).ok()?.len();
    Some(FolderRow {
        name: library::file_name(&path),
        path,
        photo_count,
        nesting: None,
    })
}

impl State {
    pub(crate) fn open_folder(&mut self, path: &Path, transaction: &mut Tx) {
        if let Err(error) = self.try_open_folder(path, transaction) {
            self.report_problem("Cannot open folder", &error);
        }
    }

    pub(crate) fn remember_current_folder(&mut self) {
        if let Some(path) = self.folder.path.clone() {
            self.settings.remember_folder(path);
            self.save_settings();
        }
        self.refresh_recent_folders();
    }

    pub(crate) fn refresh_recent_folders(&mut self) {
        let listed = self
            .settings
            .recent_folders
            .iter()
            .filter_map(|path| describe_folder(path))
            .collect();
        self.recent_folders = nested_under_open_ancestors(listed);
        self.cancel_scans_of_unlisted_folders();
    }

    pub(super) fn list_recent_folders_without_recounting(&mut self, newly_counted: Vec<FolderRow>) {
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
        let still_there = self
            .settings
            .folder_to_reopen()
            .filter(|folder| folder.is_dir())
            .map(Path::to_owned);
        let Some(folder) = still_there else {
            return false;
        };
        self.open_folder(&folder, transaction);
        true
    }

    pub(crate) fn library_is_empty(&self) -> bool {
        self.folder.path.is_none() && !self.shows_sample_content
    }

    pub(crate) fn close_open_folder(&mut self, transaction: &mut Tx) {
        match self.folder.path.clone() {
            Some(open_folder) => self.close_folder(&open_folder, transaction),
            None if self.shows_sample_content => {
                let successors = self.folders_to_open_after_closing(None);
                self.open_the_first_still_listed(&successors, transaction);
            }
            None => {}
        }
    }

    pub(crate) fn close_folder(&mut self, closed: &Path, transaction: &mut Tx) {
        self.close_folders(&[closed.to_owned()], transaction);
    }

    pub(super) fn close_folders(&mut self, closed: &[PathBuf], transaction: &mut Tx) {
        let successors = closed
            .iter()
            .find(|folder| self.is_open_folder(folder))
            .map(|open| self.folders_to_open_after_closing(Some(open)));
        for folder in closed {
            self.settings.forget_folder(folder);
            self.forget_view_of(folder);
            self.session_readings.forget(folder);
        }
        self.save_the_folder_views();
        self.save_settings();
        self.refresh_recent_folders();
        if let Some(successors) = successors {
            self.open_the_first_still_listed(&successors, transaction);
        }
    }

    pub(crate) fn is_open_folder(&self, folder: &Path) -> bool {
        (self.folder.path.as_deref()).is_some_and(|open| same_folder(open, folder))
    }

    fn folders_to_open_after_closing(&self, closed: Option<&Path>) -> Vec<PathBuf> {
        let is_closed = |folder: &Path| closed.is_some_and(|closed| same_folder(folder, closed));
        self.settings
            .folders_most_recently_opened_first()
            .into_iter()
            .filter(|folder| !is_closed(folder))
            .collect()
    }

    fn open_the_first_still_listed(&mut self, candidates: &[PathBuf], transaction: &mut Tx) {
        let still_listed = candidates.iter().find(|candidate| {
            (self.recent_folders.iter()).any(|row| same_folder(&row.path, candidate))
        });
        match still_listed.cloned() {
            Some(path) => self.open_folder(&path, transaction),
            None => self.show_empty_library(transaction),
        }
    }

    fn show_empty_library(&mut self, transaction: &mut Tx) {
        let no_photos: Arc<[Item]> = Vec::new().into();
        self.show_photos(&no_photos, Folder::default(), transaction);
    }

    pub(super) fn try_open_folder(
        &mut self,
        path: &Path,
        transaction: &mut Tx,
    ) -> Result<(), AppError> {
        let items: Arc<[Item]> = library::items_in_folder(path)?.into();
        self.show_photos(&items, Folder::at(path), transaction);
        Ok(())
    }

    fn show_photos(&mut self, items: &Arc<[Item]>, folder: Folder, transaction: &mut Tx) {
        self.remember_view_of_the_open_folder();
        self.save_the_folder_views();
        self.forget_metadata_of_the_open_folder();
        self.move_the_open_folder_readings_into_the_session();
        let mut known = self.take_what_was_read_of(folder.path.as_deref(), items);
        self.replace_photos(items, &mut known);
        self.folder = folder;
        self.remember_current_folder();
        self.read_metadata_of_the_new_photos(&mut known);
        self.check_what_changed_while_away(items, known);
        self.show_arrivals_of_the_open_folder(transaction);
        self.apply_loader_events(transaction);
        transaction.scroll_to_instant("grid", 0.0, 0.0);
        self.restore_view_of_the_open_folder(transaction);
    }

    fn read_metadata_of_the_new_photos(&mut self, known: &mut KnownReadings) {
        let photos_to_scan = (self.records.iter().enumerate())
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
        self.facts_awaited = facts_to_read.len();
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
        self.records = unculled_records(items);
        self.thumbnails = Default::default();
        self.loupe.images.clear();
        self.orientations.clear();
        self.crops.clear();
        self.compare_panes.clear();
        self.placeholders = Placeholders::default();
        self.ingest.unbind_arrivals();
        self.shows_sample_content = false;
        self.view_mode = ViewMode::Grid;
        self.filter = Filter::default();
        self.search = Default::default();
        self.grid.scroll_offset.set(0.0);
        self.grid.visible_positions = 0..0;
        self.show_known_facts_and_marks(known);
        self.start_at_first_photo();
    }
}
