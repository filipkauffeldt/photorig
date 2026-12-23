use std::path::{Path, PathBuf};

use photorig_state::{StateDatabase, Writing};
use serde::Deserialize;

use super::records::{Change, ListsAsLastSaved, SaveError, write};
use crate::config_files;
use crate::folder_history::FolderHistory;
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::panels::Panels;
use crate::recent_templates::RecentTemplates;
use crate::saved_folder_view::SavedFolderView;
use crate::sidebar_layout::SidebarLayout;
use crate::state::DialogFolders;

const FOLDER_VIEWS_FORMAT_VERSION: u32 = 1;
const RETIRED_SETTINGS_KEYS: [&str; 9] = [
    "recent_folders",
    "folders_by_recency",
    "views_by_recency",
    "views_hidden_from_the_switcher",
    "last_opened_folder",
    "recent_templates",
    "forgotten_templates",
    "dialog_folders",
    "panels",
];
const UPLOADS_TABLE: &str = "uploads";
const RETIRED_UPLOADS_KEY: &str = "last_destination";

// One per group of data taken over, not per file: keys taken from the settings file later get a
// source of their own, so that they are still read by someone who already has these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    FoldersAndPanelsInSettings,
    SidebarLayout,
    FolderViews,
}

impl Source {
    const ALL: [Source; 3] = [
        Source::FoldersAndPanelsInSettings,
        Source::SidebarLayout,
        Source::FolderViews,
    ];

    fn recorded_name(self) -> &'static str {
        match self {
            Source::FoldersAndPanelsInSettings => "folders and panels in settings.toml",
            Source::SidebarLayout => "sidebar.toml",
            Source::FolderViews => "folder-views.toml",
        }
    }
}

pub(super) struct OldSources {
    // `None` when the settings file could not be read: it is tried again at the next start.
    pub(crate) settings: Option<OldSettingsState>,
    pub(crate) sidebar_layout: Option<PathBuf>,
    pub(crate) folder_views: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct OldSettingsState {
    #[serde(with = "crate::saved_path::list")]
    recent_folders: Vec<PathBuf>,
    #[serde(with = "crate::saved_path::list")]
    folders_by_recency: Vec<PathBuf>,
    views_by_recency: Vec<ViewedFolders>,
    views_hidden_from_the_switcher: Vec<ViewedFolders>,
    #[serde(with = "crate::saved_path::option")]
    last_opened_folder: Option<PathBuf>,
    #[serde(with = "crate::saved_path::list")]
    recent_templates: Vec<PathBuf>,
    #[serde(with = "crate::saved_path::list")]
    forgotten_templates: Vec<PathBuf>,
    dialog_folders: Option<DialogFolders>,
    panels: Option<Panels>,
    uploads: OldUploadsState,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OldUploadsState {
    last_destination: Option<String>,
}

// What a settings file still holds of the keys that are state, in the shape it has there.
pub(crate) fn state_keys_in(settings_toml: &str) -> toml::Table {
    let Ok(mut settings) = toml::from_str::<toml::Table>(settings_toml) else {
        return toml::Table::new();
    };
    let mut state_keys: toml::Table = RETIRED_SETTINGS_KEYS
        .into_iter()
        .filter_map(|key| Some((key.to_owned(), settings.remove(key)?)))
        .collect();
    let last_destination = settings
        .get_mut(UPLOADS_TABLE)
        .and_then(toml::Value::as_table_mut)
        .and_then(|uploads| uploads.remove(RETIRED_UPLOADS_KEY));
    if let Some(name) = last_destination {
        let uploads = toml::Table::from_iter([(RETIRED_UPLOADS_KEY.to_owned(), name)]);
        state_keys.insert(UPLOADS_TABLE.into(), uploads.into());
    }
    state_keys
}

impl OldSettingsState {
    pub(crate) fn from_keys(keys: toml::Table) -> Result<Self, toml::de::Error> {
        keys.try_into()
    }

    fn into_changes(self) -> Vec<Change> {
        let mut folders_by_recency = self.folders_by_recency;
        if let Some(last_opened) = self.last_opened_folder {
            folders_by_recency.insert(0, last_opened);
        }
        let history = FolderHistory {
            recent_folders: self.recent_folders,
            folders_by_recency,
            views_by_recency: self.views_by_recency,
            views_hidden_from_the_switcher: self.views_hidden_from_the_switcher,
        };
        let history = with_views_ranked_like_the_folders_when_none_were_kept(
            history.with_folders_resolved_and_listed_once(),
        );
        let templates = RecentTemplates {
            recent: self.recent_templates,
            forgotten: self.forgotten_templates,
        };
        [
            (history != FolderHistory::default()).then_some(Change::FolderHistory(history)),
            (templates != RecentTemplates::default()).then_some(Change::RecentTemplates(templates)),
            self.dialog_folders.map(Change::DialogFolders),
            self.uploads.last_destination.map(Change::LastDestination),
            self.panels
                .map(|panels| Change::Panels(panels.with_the_filmstrip_off_its_old_default())),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

fn with_views_ranked_like_the_folders_when_none_were_kept(
    mut history: FolderHistory,
) -> FolderHistory {
    if history.views_by_recency.is_empty() {
        history.views_by_recency = (history.folders_by_recency.iter())
            .map(|folder| ViewedFolders::These(FolderSet::one(folder)))
            .collect();
    }
    history
}

struct FoundInSource {
    changes: Vec<Change>,
    file_to_delete: Option<PathBuf>,
}

impl FoundInSource {
    fn nothing() -> Self {
        Self {
            changes: Vec::new(),
            file_to_delete: None,
        }
    }
}

// A database that cannot answer is left as not having them, so the settings file keeps its keys.
pub(super) fn is_still_to_import_settings(database: &StateDatabase) -> bool {
    let source = Source::FoldersAndPanelsInSettings.recorded_name();
    !matches!(database.is_imported(source), Ok(true))
}

// One transaction records what was taken with the fact that it was, so a crash before the commit
// leaves every old file to be read again and a crash after it reads none of them.
pub(super) fn import(database: &mut StateDatabase, mut old: OldSources) -> Result<(), SaveError> {
    if is_everything_imported(database)? {
        return Ok(());
    }
    let mut files_to_delete = Vec::new();
    database.write(|writing| {
        for source in Source::ALL {
            if !writing.is_imported(source.recorded_name())? {
                files_to_delete.extend(import_source(writing, source, &mut old)?);
            }
        }
        Ok::<_, SaveError>(())
    })?;
    delete_the_imported_files(&files_to_delete);
    Ok(())
}

// Asked before writing anything, so that an ordinary start takes no write lock.
fn is_everything_imported(database: &StateDatabase) -> Result<bool, SaveError> {
    for source in Source::ALL {
        if !database.is_imported(source.recorded_name())? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn import_source(
    writing: &Writing<'_>,
    source: Source,
    old: &mut OldSources,
) -> Result<Option<PathBuf>, SaveError> {
    let Some(found) = read_old_source(source, old) else {
        return Ok(None);
    };
    for change in &found.changes {
        write(writing, change, &ListsAsLastSaved::default())?;
    }
    writing.record_import(source.recorded_name())?;
    Ok(found.file_to_delete)
}

// `None` leaves the source to be tried again at the next start.
fn read_old_source(source: Source, old: &mut OldSources) -> Option<FoundInSource> {
    match source {
        Source::FoldersAndPanelsInSettings => Some(FoundInSource {
            changes: old.settings.take()?.into_changes(),
            file_to_delete: None,
        }),
        Source::SidebarLayout => read_old_file(old.sidebar_layout.as_deref(), read_sidebar_layout),
        Source::FolderViews => read_old_file(old.folder_views.as_deref(), read_folder_views),
    }
}

fn read_old_file(path: Option<&Path>, parse: fn(&str) -> Option<Change>) -> Option<FoundInSource> {
    let Some(path) = path else {
        return Some(FoundInSource::nothing());
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(FoundInSource::nothing());
        }
        Err(_) => None,
    };
    match text.as_deref().and_then(parse) {
        Some(change) => Some(FoundInSource {
            changes: vec![change],
            file_to_delete: Some(path.to_owned()),
        }),
        None => {
            config_files::set_aside_as_bad(path).ok()?;
            Some(FoundInSource::nothing())
        }
    }
}

fn read_sidebar_layout(text: &str) -> Option<Change> {
    toml::from_str::<SidebarLayout>(text)
        .ok()
        .map(Change::SidebarLayout)
}

#[derive(Deserialize)]
struct OldFolderViewsFile {
    #[serde(default = "folder_views_format_version")]
    version: u32,
    #[serde(default, rename = "folder")]
    oldest_first: Vec<SavedFolderView>,
}

fn folder_views_format_version() -> u32 {
    FOLDER_VIEWS_FORMAT_VERSION
}

fn read_folder_views(text: &str) -> Option<Change> {
    let file: OldFolderViewsFile = toml::from_str(text).ok()?;
    (file.version <= FOLDER_VIEWS_FORMAT_VERSION).then_some(Change::FolderViews(file.oldest_first))
}

fn delete_the_imported_files(files: &[PathBuf]) {
    for file in files {
        if let Err(failure) = std::fs::remove_file(file) {
            eprintln!("saved state: {}: {failure}", file.display());
        }
    }
}
