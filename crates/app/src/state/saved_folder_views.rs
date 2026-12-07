use std::path::{Path, PathBuf};
use std::time::Duration;

use rune::Tx;

use super::folder_memory::{FolderMemory, RememberedPlace, RememberedView};
use super::mark_filter::{CheckGroup, MarkFilter};
use super::{Filter, State};
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::folder_views_file::{self, FolderViewsFile, SavedChecks, SavedFolderView, SavedPlace};

const SECONDS_BETWEEN_SAVES: f64 = 1.0;
const PHOTOS_KEPT_ON_EACH_SIDE_OF_THE_CURSOR: usize = 100;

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

impl State {
    pub(crate) fn load_the_folder_views(&mut self) {
        let Some(path) = self.folder_views_path() else {
            return;
        };
        match folder_views_file::load(&path) {
            Ok(Some(file)) => self.remember_the_folder_views_of(file),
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
        match self.saving_folder_views.turn_at(now) {
            SavingTurn::WaitFor(wait) => self.wake_when_the_wait_is_over(wait, transaction),
            SavingTurn::Due => self.save_the_open_folder_view_if_it_changed(now),
        }
    }

    pub(crate) fn remember_and_save_the_folder_views(&mut self) {
        self.remember_view_of_the_open_folder();
        self.save_the_folder_views();
    }

    pub(super) fn save_the_folder_views(&mut self) {
        if self.folder_views_path().is_none() {
            return;
        }
        let views = self.folder_memory.views_least_recently_used_first();
        let file = FolderViewsFile::new(views.iter().map(saved_view_of).collect());
        let written = file
            .to_toml()
            .map_err(|failure| failure.to_string())
            .and_then(|toml| {
                (self.config.save_folder_views(&toml)).map_err(|failure| failure.to_string())
            });
        if let Err(failure) = written {
            eprintln!("folder state: {failure}");
        }
    }

    fn folder_views_path(&self) -> Option<PathBuf> {
        self.config
            .folder_views
            .clone()
            .filter(|_| self.config.writable)
    }

    fn wake_when_the_wait_is_over(&mut self, wait: Duration, transaction: &mut Tx) {
        if self.saving_folder_views.wake_is_pending {
            return;
        }
        self.saving_folder_views.wake_is_pending = true;
        transaction.wake_after(wait);
    }

    fn save_the_open_folder_view_if_it_changed(&mut self, now: f64) {
        self.saving_folder_views = SavingSchedule {
            last_checked_at: Some(now),
            wake_is_pending: false,
        };
        if self.remember_changes_to_the_open_folder_view() {
            self.save_the_folder_views();
        }
    }

    fn remember_the_folder_views_of(&mut self, file: FolderViewsFile) {
        let settings = &self.settings;
        let views = file
            .folders
            .into_iter()
            .map(restored_view_of)
            .filter(|view| is_on_disk(&view.folders) && settings.can_show(&view.folders))
            .collect();
        self.folder_memory = FolderMemory::restored(views);
    }
}

fn is_on_disk(folders: &ViewedFolders) -> bool {
    match folders {
        ViewedFolders::All => true,
        ViewedFolders::These(set) => set.folders().iter().all(|folder| folder.is_dir()),
    }
}

fn saved_view_of(view: &RememberedView) -> SavedFolderView {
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
        photos_around_the_cursor: photos_around_the_cursor(view)
            .iter()
            .filter_map(name_of)
            .collect(),
        compare_panes: view.compare_panes.iter().filter_map(name_of).collect(),
        tags: saved_checks_of(&view.filter.marks.tags),
        stars: saved_checks_of(&view.filter.marks.stars),
        labels: saved_checks_of(&view.filter.marks.labels),
        camera: view.filter.camera.clone(),
        search_text: view.filter.search_text.clone(),
        search_is_open: view.search_is_open,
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
        photos_in_order: (saved.photos_around_the_cursor.iter())
            .map(photo_named)
            .collect(),
        compare_panes: saved.compare_panes.iter().map(photo_named).collect(),
        filter: Filter {
            marks: MarkFilter {
                tags: restored_checks_of(&saved.tags),
                stars: restored_checks_of(&saved.stars),
                labels: restored_checks_of(&saved.labels),
            },
            camera: saved.camera.clone(),
            search_text: saved.search_text.clone(),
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

fn photos_around_the_cursor(view: &RememberedView) -> &[PathBuf] {
    let position = view
        .cursor
        .as_ref()
        .and_then(|cursor| {
            view.photos_in_order
                .iter()
                .position(|photo| photo == cursor)
        })
        .unwrap_or(0);
    let first = position.saturating_sub(PHOTOS_KEPT_ON_EACH_SIDE_OF_THE_CURSOR);
    let end =
        (position + PHOTOS_KEPT_ON_EACH_SIDE_OF_THE_CURSOR + 1).min(view.photos_in_order.len());
    &view.photos_in_order[first..end]
}
