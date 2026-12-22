use std::path::{Path, PathBuf};
use std::time::Duration;

use rune::Tx;

use super::super::mark_filter::{CheckGroup, MarkFilter};
use super::super::{Filter, State};
use super::FolderList;
use super::memory::{RememberedPlace, RememberedView};
use super::view_writer::FolderViewsToWrite;
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::folder_views_file::{self, FolderViewsFile, SavedChecks, SavedFolderView, SavedPlace};

const SECONDS_BETWEEN_SAVES: f64 = 1.0;

#[derive(Default)]
pub(super) struct SavingSchedule {
    last_checked_at: Option<f64>,
    wake_is_pending: bool,
}

enum SavingTurn {
    Due,
    WaitFor(Duration),
}

impl SavingSchedule {
    fn turn_at(&self, now: f64) -> SavingTurn {
        let Some(last_checked_at) = self.last_checked_at else {
            return SavingTurn::Due;
        };
        let wait = last_checked_at + SECONDS_BETWEEN_SAVES - now;
        match wait > 0.0 {
            true => SavingTurn::WaitFor(Duration::from_secs_f64(wait)),
            false => SavingTurn::Due,
        }
    }
}

impl FolderList {
    fn saving_turn_at(&self, now: f64) -> SavingTurn {
        self.saving_views.turn_at(now)
    }

    fn wake_when_the_save_wait_is_over(&mut self, wait: Duration, transaction: &mut Tx) {
        if self.saving_views.wake_is_pending {
            return;
        }
        self.saving_views.wake_is_pending = true;
        transaction.wake_after(wait);
    }

    fn note_views_checked_at(&mut self, now: f64) {
        self.saving_views = SavingSchedule {
            last_checked_at: Some(now),
            wake_is_pending: false,
        };
    }

    pub(super) fn write_the_folder_views_in_the_background(&mut self, request: FolderViewsToWrite) {
        self.view_writer.write_the_latest(request);
    }

    pub(super) fn wait_for_the_folder_views_to_be_written(&self) {
        self.view_writer.wait_until_written();
    }

    fn remember_the_folder_views_of(&mut self, file: FolderViewsFile) {
        let views = file.folders.into_iter().map(restored_view_of).collect();
        self.restore_the_folder_views(views);
    }
}

impl State {
    pub(crate) fn load_the_folder_views(&mut self) {
        let Some(path) = self.folder_views_path() else {
            return;
        };
        match folder_views_file::load(&path) {
            Ok(Some(file)) => self.folder_list.remember_the_folder_views_of(file),
            Ok(None) => {}
            Err(_) => {
                folder_views_file::set_aside_as_bad(&path).ok();
            }
        }
    }

    pub(crate) fn save_the_folder_views_when_due(&mut self, now: f64, transaction: &mut Tx) {
        if self.folder_views_path().is_none() || self.listed_open_folders().is_none() {
            return;
        }
        match self.folder_list.saving_turn_at(now) {
            SavingTurn::WaitFor(wait) => self
                .folder_list
                .wake_when_the_save_wait_is_over(wait, transaction),
            SavingTurn::Due => self.save_the_open_folder_view_if_it_changed(now),
        }
    }

    pub(crate) fn remember_and_save_the_folder_views(&mut self) {
        self.remember_view_of_the_open_folder();
        self.save_the_folder_views();
    }

    pub(in crate::state) fn save_the_folder_views(&mut self) {
        let Some(destination) = self.folder_views_path() else {
            return;
        };
        let Some(views) = self.folder_list.take_unsaved_views() else {
            return;
        };
        self.folder_list
            .write_the_folder_views_in_the_background(FolderViewsToWrite { destination, views });
    }

    pub(crate) fn wait_for_the_folder_views_to_be_written(&self) {
        self.folder_list.wait_for_the_folder_views_to_be_written();
    }

    fn folder_views_path(&self) -> Option<PathBuf> {
        self.config
            .folder_views
            .clone()
            .filter(|_| self.config.writable)
    }

    fn save_the_open_folder_view_if_it_changed(&mut self, now: f64) {
        self.folder_list.note_views_checked_at(now);
        if self.remember_changes_to_the_open_folder_view() {
            self.save_the_folder_views();
        }
    }
}

pub(super) fn saved_view_of(view: &RememberedView) -> SavedFolderView {
    let single = view.folders.single();
    let name_of = |photo: &PathBuf| match single {
        Some(folder) => name_in_folder(folder, photo),
        None => photo.to_str().map(str::to_owned),
    };
    let (all, several) = match &view.folders {
        ViewedFolders::All => (true, Vec::new()),
        ViewedFolders::These(_) if single.is_some() => (false, Vec::new()),
        ViewedFolders::These(set) => (false, set.folders().to_vec()),
    };
    SavedFolderView {
        path: single.map(Path::to_owned).unwrap_or_default(),
        folders: several,
        all,
        selected: view.selected.iter().filter_map(name_of).collect(),
        anchor: view.anchor.as_ref().and_then(name_of),
        cursor: view.cursor.as_ref().and_then(name_of),
        photos_around_the_cursor: view
            .photos_around_the_cursor
            .iter()
            .filter_map(name_of)
            .collect(),
        compare_panes: view.compare_panes.iter().filter_map(name_of).collect(),
        tags: saved_checks_of(&view.filter.marks.tags),
        stars: saved_checks_of(&view.filter.marks.stars),
        labels: saved_checks_of(&view.filter.marks.labels),
        sent: view.filter.sent,
        camera: view.filter.camera.clone(),
        search_text: view.filter.search_text.clone(),
        search_is_open: view.search_is_open,
        details: view.filter.details.clone(),
        place: view.place.as_ref().and_then(|place| {
            Some(SavedPlace {
                photo: name_of(&place.photo)?,
                screen_y: place.screen_y,
            })
        }),
    }
}

fn restored_view_of(saved: SavedFolderView) -> RememberedView {
    let photo_named = |name: &String| saved.path.join(name);
    RememberedView {
        selected: saved.selected.iter().map(photo_named).collect(),
        anchor: saved.anchor.as_ref().map(photo_named),
        cursor: saved.cursor.as_ref().map(photo_named),
        photos_around_the_cursor: (saved.photos_around_the_cursor.iter())
            .map(photo_named)
            .collect(),
        compare_panes: saved.compare_panes.iter().map(photo_named).collect(),
        filter: Filter {
            marks: MarkFilter {
                tags: restored_checks_of(&saved.tags),
                stars: CheckGroup::restored_stars(saved.stars.enabled, &saved.stars.checked),
                labels: restored_checks_of(&saved.labels),
            },
            sent: saved.sent,
            camera: saved.camera.clone(),
            search_text: saved.search_text.clone(),
            details: saved.details.clone(),
        },
        search_is_open: saved.search_is_open,
        place: saved.place.as_ref().map(|place| RememberedPlace {
            photo: photo_named(&place.photo),
            screen_y: place.screen_y,
        }),
        folders: viewed_folders_of(saved.path, saved.folders, saved.all),
    }
}

fn viewed_folders_of(path: PathBuf, several: Vec<PathBuf>, all: bool) -> ViewedFolders {
    match (all, several.is_empty()) {
        (true, _) => ViewedFolders::All,
        (false, false) => ViewedFolders::These(FolderSet::of(several)),
        (false, true) => ViewedFolders::These(FolderSet::one(&path)),
    }
}

fn saved_checks_of<const OPTIONS: usize>(group: &CheckGroup<OPTIONS>) -> SavedChecks {
    SavedChecks {
        enabled: group.enabled,
        checked: group.checked_options().to_vec(),
    }
}

fn restored_checks_of<const OPTIONS: usize>(saved: &SavedChecks) -> CheckGroup<OPTIONS> {
    CheckGroup::restored(saved.enabled, &saved.checked)
}

fn name_in_folder(folder: &Path, photo: &Path) -> Option<String> {
    photo.strip_prefix(folder).ok()?.to_str().map(str::to_owned)
}
