use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_core::path::display_path;
use photorig_state::{QueuedUploadKey, StateDatabase, StateError, Writing};
use photorig_transfer::TransferError;
use serde::Deserialize;

use super::records::{Change, ListsAsLastSaved, SaveError, write};
use crate::config_files;
use crate::error::describe;
use crate::folder_history::FolderHistory;
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::ingest::IngestOptions;
use crate::panels::Panels;
use crate::problem::Problem;
use crate::recent_templates::RecentTemplates;
use crate::saved_folder_view::SavedFolderView;
use crate::send::SendOptions;
use crate::sidebar_layout::SidebarLayout;
use crate::state::DialogFolders;
use crate::thumbnails_per_row::ThumbnailsPerRow;
use crate::upload::marks_file::{self, KeptMark, MarkWrite, MarksFileError, SendAttempt};
use crate::upload::queue_file::{self, QueueFile, QueueFileError, SentRecord};

const FOLDER_VIEWS_FORMAT_VERSION: u32 = 1;
const UNREADABLE_QUEUE: &str = "Upload queue could not be read";
const UNREADABLE_DESTINATIONS: &str = "Upload destinations could not be read";
const RETIRED_SETTINGS_KEYS: [&str; 11] = [
    "recent_folders",
    "folders_by_recency",
    "views_by_recency",
    "views_hidden_from_the_switcher",
    "last_opened_folder",
    "recent_templates",
    "forgotten_templates",
    "dialog_folders",
    "panels",
    "metadata_template",
    "ingest",
];
const RETIRED_KEYS_IN_TABLES: [(&str, &str); 3] = [
    ("uploads", "last_destination"),
    ("uploads", "options"),
    ("general", "thumbnails_per_row"),
];

// One per group of data, not per file, so that keys taken from settings.toml later still get read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    FoldersAndPanelsInSettings,
    SidebarLayout,
    FolderViews,
    JobChoicesInSettings,
    UploadMarks,
    UploadQueue,
    SendOptionsInSettings,
}

impl Source {
    const ALL: [Source; 7] = [
        Source::FoldersAndPanelsInSettings,
        Source::SidebarLayout,
        Source::FolderViews,
        Source::JobChoicesInSettings,
        Source::UploadMarks,
        Source::UploadQueue,
        Source::SendOptionsInSettings,
    ];
    const IN_SETTINGS: [Source; 3] = [
        Source::FoldersAndPanelsInSettings,
        Source::JobChoicesInSettings,
        Source::SendOptionsInSettings,
    ];

    fn recorded_name(self) -> &'static str {
        match self {
            Source::FoldersAndPanelsInSettings => "folders and panels in settings.toml",
            Source::SidebarLayout => "sidebar.toml",
            Source::FolderViews => "folder-views.toml",
            Source::JobChoicesInSettings => "job choices in settings.toml",
            Source::UploadMarks => "upload-marks.txt",
            Source::UploadQueue => "upload-queue.toml",
            Source::SendOptionsInSettings => "send options in settings.toml",
        }
    }
}

#[derive(Default)]
pub(crate) enum OldData<Found> {
    Read(Found),
    #[default]
    RetryNextStart,
}

#[derive(Default)]
pub(super) struct OldSources {
    pub(crate) settings: OldData<OldSettingsState>,
    pub(crate) sidebar_layout: Option<PathBuf>,
    pub(crate) folder_views: Option<PathBuf>,
    pub(crate) upload_marks: Option<PathBuf>,
    pub(crate) upload_queue: Option<PathBuf>,
    pub(crate) upload_presets: Option<PathBuf>,
    pub(crate) known_hosts: Option<PathBuf>,
    pub(super) marks_found: OldMarks,
    pub(super) has_the_destinations: bool,
    pub(crate) problems: Vec<Problem>,
}

#[derive(Default, PartialEq)]
pub(super) enum OldMarks {
    #[default]
    NoFile,
    Read,
    Unreadable,
}

#[derive(Debug, Default)]
pub(crate) struct OldSettingsState {
    folders_and_panels: OldFoldersAndPanels,
    job_choices: OldJobChoices,
    send_options: OldSendOptions,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OldSendOptions {
    uploads: OldSendOptionsByName,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OldSendOptionsByName {
    options: BTreeMap<String, SendOptions>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OldFoldersAndPanels {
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

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OldJobChoices {
    #[serde(with = "crate::saved_path::option")]
    metadata_template: Option<PathBuf>,
    ingest: Option<OldIngest>,
    general: OldGeneral,
}

#[derive(Debug, Deserialize)]
struct OldIngest {
    #[serde(default, with = "crate::saved_path::option")]
    template: Option<PathBuf>,
    #[serde(flatten)]
    options: IngestOptions,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OldGeneral {
    thumbnails_per_row: Option<ThumbnailsPerRow>,
}

pub(crate) fn state_keys_in(settings_toml: &str) -> toml::Table {
    let Ok(mut settings) = toml::from_str::<toml::Table>(settings_toml) else {
        return toml::Table::new();
    };
    let mut state_keys: toml::Table = RETIRED_SETTINGS_KEYS
        .into_iter()
        .filter_map(|key| Some((key.to_owned(), settings.remove(key)?)))
        .collect();
    for (table, key) in RETIRED_KEYS_IN_TABLES {
        let value = settings
            .get_mut(table)
            .and_then(toml::Value::as_table_mut)
            .and_then(|table| table.remove(key));
        if let Some(value) = value {
            let kept_table = state_keys
                .entry(table)
                .or_insert_with(|| toml::Table::new().into());
            if let Some(kept_table) = kept_table.as_table_mut() {
                kept_table.insert(key.into(), value);
            }
        }
    }
    state_keys
}

impl OldSettingsState {
    pub(crate) fn from_keys(keys: toml::Table) -> Result<Self, toml::de::Error> {
        Ok(Self {
            folders_and_panels: keys.clone().try_into()?,
            job_choices: keys.clone().try_into()?,
            send_options: keys.try_into()?,
        })
    }
}

impl OldFoldersAndPanels {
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

impl OldSendOptions {
    fn into_changes(self) -> Vec<Change> {
        let options = (self.uploads.options.into_iter())
            .map(|(name, options)| (name, options.with_size_limit_in_range()))
            .collect();
        vec![Change::ImportedSendOptions(options)]
    }
}

impl OldJobChoices {
    fn into_changes(self) -> Vec<Change> {
        let (ingest_template, options) = match self.ingest {
            Some(ingest) => (ingest.template, Some(ingest.options)),
            None => (None, None),
        };
        // PhotoRig 0.x kept a second template under `[ingest]`, which wins over the other.
        let active_template = ingest_template.or(self.metadata_template);
        [
            options.map(Change::IngestOptions),
            active_template.map(|template| Change::ActiveTemplate(Some(template))),
            (self.general.thumbnails_per_row).map(Change::ThumbnailsPerRow),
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

pub(super) fn is_still_to_import_settings(database: &StateDatabase) -> bool {
    Source::IN_SETTINGS
        .into_iter()
        .any(|source| !matches!(database.is_imported(source.recorded_name()), Ok(true)))
}

pub(super) fn import(database: &mut StateDatabase, old: &mut OldSources) -> Result<(), SaveError> {
    import_the_old_destinations(database, old)?;
    import_the_old_host_keys(database, old)?;
    if is_everything_imported(database)? {
        return Ok(());
    }
    let mut files_to_delete = Vec::new();
    database.write(|writing| {
        for source in Source::ALL {
            if !writing.is_imported(source.recorded_name())? {
                files_to_delete.extend(import_source(writing, source, old)?);
            }
        }
        Ok::<_, SaveError>(())
    })?;
    delete_the_imported_files(&files_to_delete);
    Ok(())
}

fn import_the_old_destinations(
    database: &mut StateDatabase,
    old: &mut OldSources,
) -> Result<(), SaveError> {
    match database.import_destinations(old.upload_presets.as_deref()) {
        Ok(passwords_not_moved) => {
            for not_moved in passwords_not_moved {
                let destination = not_moved.destination;
                eprintln!(
                    "preset {destination}: password not moved: {}",
                    not_moved.failure
                );
            }
        }
        Err(StateError::Transfer(failure)) => set_aside_the_unreadable_destinations(
            database,
            old.upload_presets.as_deref(),
            &failure,
            &mut old.problems,
        )?,
        Err(failure) => return Err(failure.into()),
    }
    old.has_the_destinations = database.destinations_are_imported()?;
    Ok(())
}

fn set_aside_the_unreadable_destinations(
    database: &mut StateDatabase,
    path: Option<&Path>,
    failure: &TransferError,
    problems: &mut Vec<Problem>,
) -> Result<(), SaveError> {
    let is_damaged = matches!(failure, TransferError::PresetFileInvalid { .. });
    let kept = path
        .filter(|_| is_damaged)
        .and_then(|path| config_files::set_aside_as_bad(path).ok());
    let detail = match kept {
        Some(kept) => {
            database.import_destinations(path)?;
            format!(
                "{}. The file was kept as {}.",
                describe(failure),
                display_path(&kept)
            )
        }
        None => describe(failure),
    };
    problems.push(Problem::new(UNREADABLE_DESTINATIONS, detail));
    Ok(())
}

fn import_the_old_host_keys(
    database: &mut StateDatabase,
    old: &mut OldSources,
) -> Result<(), SaveError> {
    match database.import_known_hosts(old.known_hosts.as_deref()) {
        Err(StateError::Transfer(failure)) => eprintln!("saved state: {failure}"),
        imported => imported?,
    }
    Ok(())
}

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
    let OldData::Read(found) = read_old_source(source, old) else {
        return Ok(None);
    };
    for change in &found.changes {
        write(writing, change, &ListsAsLastSaved::default())?;
    }
    writing.record_import(source.recorded_name())?;
    Ok(found.file_to_delete)
}

fn read_old_source(source: Source, old: &mut OldSources) -> OldData<FoundInSource> {
    match source {
        Source::FoldersAndPanelsInSettings => read_old_settings(&mut old.settings, |settings| {
            std::mem::take(&mut settings.folders_and_panels).into_changes()
        }),
        Source::JobChoicesInSettings => read_old_settings(&mut old.settings, |settings| {
            std::mem::take(&mut settings.job_choices).into_changes()
        }),
        Source::SidebarLayout => read_old_file(old.sidebar_layout.as_deref(), read_sidebar_layout),
        Source::FolderViews => read_old_file(old.folder_views.as_deref(), read_folder_views),
        Source::UploadMarks => read_old_marks(old),
        Source::UploadQueue => read_old_queue(old),
        Source::SendOptionsInSettings => match old.has_the_destinations {
            true => read_old_settings(&mut old.settings, |settings| {
                std::mem::take(&mut settings.send_options).into_changes()
            }),
            false => OldData::RetryNextStart,
        },
    }
}

fn read_old_marks(old: &mut OldSources) -> OldData<FoundInSource> {
    let Some(path) = old.upload_marks.as_deref() else {
        return OldData::Read(FoundInSource::nothing());
    };
    let failure = match marks_file::load(path) {
        Ok(None) => return OldData::Read(FoundInSource::nothing()),
        Ok(Some(oldest_first)) => {
            old.marks_found = OldMarks::Read;
            let writes = (oldest_first.into_iter())
                .map(|(photo, attempt)| MarkWrite::Add { photo, attempt })
                .collect();
            return OldData::Read(FoundInSource {
                changes: vec![Change::UploadMarks(writes)],
                file_to_delete: Some(path.to_owned()),
            });
        }
        Err(failure) => failure,
    };
    eprintln!("upload marks: {failure}");
    let is_damaged = matches!(failure, MarksFileError::NotAMarksFile { .. });
    if is_damaged && config_files::set_aside_as_bad(path).is_ok() {
        return OldData::Read(FoundInSource::nothing());
    }
    old.marks_found = OldMarks::Unreadable;
    OldData::RetryNextStart
}

fn read_old_queue(old: &mut OldSources) -> OldData<FoundInSource> {
    if old.marks_found == OldMarks::Unreadable {
        return OldData::RetryNextStart;
    }
    let Some(path) = old.upload_queue.as_deref() else {
        return OldData::Read(FoundInSource::nothing());
    };
    match queue_file::load(path) {
        Ok(None) => OldData::Read(FoundInSource::nothing()),
        Ok(Some(file)) => OldData::Read(FoundInSource {
            changes: changes_of_the_old_queue(file, &old.marks_found),
            file_to_delete: Some(path.to_owned()),
        }),
        Err(failure) => set_aside_the_unreadable_queue(path, &failure, &mut old.problems),
    }
}

fn set_aside_the_unreadable_queue(
    path: &Path,
    failure: &QueueFileError,
    problems: &mut Vec<Problem>,
) -> OldData<FoundInSource> {
    let (found, detail) = match config_files::set_aside_as_bad(path) {
        Ok(kept) => (
            OldData::Read(FoundInSource::nothing()),
            format!(
                "{}. The file was kept as {}.",
                describe(failure),
                display_path(&kept)
            ),
        ),
        Err(_) => (OldData::RetryNextStart, describe(failure)),
    };
    problems.push(Problem::new(UNREADABLE_QUEUE, detail));
    found
}

fn changes_of_the_old_queue(file: QueueFile, marks_found: &OldMarks) -> Vec<Change> {
    let unmarked_sends = match marks_found {
        OldMarks::NoFile => marks_for_the_sent_photos(&file.sent),
        OldMarks::Read | OldMarks::Unreadable => Vec::new(),
    };
    let jobs = (0..).zip(file.jobs).map(|(position, job)| {
        let key = QueuedUploadKey {
            run: 0,
            listed_as: position,
            job: position,
        };
        (key, Some(job))
    });
    vec![
        Change::UploadQueue(jobs.collect()),
        Change::UploadMarks(unmarked_sends),
    ]
}

// Versions from before marks were kept left only what was sent.
fn marks_for_the_sent_photos(sent: &[SentRecord]) -> Vec<MarkWrite> {
    let mut marked = HashSet::new();
    sent.iter()
        .filter(|record| marked.insert(&record.photo))
        .map(|record| MarkWrite::Add {
            photo: record.photo.clone(),
            attempt: SendAttempt {
                outcome: KeptMark::Sent,
                details: None,
            },
        })
        .collect()
}

fn read_old_settings(
    settings: &mut OldData<OldSettingsState>,
    take_changes: fn(&mut OldSettingsState) -> Vec<Change>,
) -> OldData<FoundInSource> {
    match settings {
        OldData::Read(settings) => OldData::Read(FoundInSource {
            changes: take_changes(settings),
            file_to_delete: None,
        }),
        OldData::RetryNextStart => OldData::RetryNextStart,
    }
}

fn read_old_file(path: Option<&Path>, parse: fn(&str) -> Option<Change>) -> OldData<FoundInSource> {
    let Some(path) = path else {
        return OldData::Read(FoundInSource::nothing());
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return OldData::Read(FoundInSource::nothing());
        }
        Err(_) => None,
    };
    match text.as_deref().and_then(parse) {
        Some(change) => OldData::Read(FoundInSource {
            changes: vec![change],
            file_to_delete: Some(path.to_owned()),
        }),
        None => match config_files::set_aside_as_bad(path) {
            Ok(_) => OldData::Read(FoundInSource::nothing()),
            Err(_) => OldData::RetryNextStart,
        },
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
