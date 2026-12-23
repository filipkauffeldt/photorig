use std::path::{Path, PathBuf};

use chrono::DateTime;
use photorig_state::{
    FolderHistoryRows, FolderViewRow, QueuedUploadKey, SendRow, StateDatabase, StateError,
    TemplateRows, Writing,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::folder_history::FolderHistory;
use crate::folder_identity::ViewedFolders;
use crate::ingest::IngestOptions;
use crate::panels::Panels;
use crate::recent_templates::RecentTemplates;
use crate::saved_folder_view::SavedFolderView;
use crate::sidebar_layout::SidebarLayout;
use crate::state::{DialogFolders, KEPT_FOLDER_VIEWS};
use crate::thumbnails_per_row::ThumbnailsPerRow;
use crate::upload::marks_file::{KEPT_UPLOAD_MARKS, KeptMark, MarkWrite, SendAttempt, SendDetails};
use crate::upload::queue_file::{ChangedJobs, SavedJob};

const FOLDERS_DIALOG: &str = "folders";
const SETUP_FILES_DIALOG: &str = "setup_files";

#[derive(Debug, thiserror::Error)]
pub(crate) enum SaveError {
    #[error(transparent)]
    Database(#[from] StateError),
    #[error("cannot encode the saved state: {0}")]
    Unencodable(#[from] toml::ser::Error),
    #[error("cannot start the writer: {0}")]
    NoWriter(std::io::Error),
    #[error("the writer stopped unexpectedly")]
    WriterStopped,
}

#[derive(Debug, Default)]
pub(crate) struct SavedState {
    pub(crate) folder_history: FolderHistory,
    pub(crate) folder_views_oldest_first: Vec<SavedFolderView>,
    pub(crate) recent_templates: RecentTemplates,
    pub(crate) dialog_folders: DialogFolders,
    pub(crate) last_destination: Option<String>,
    pub(crate) panels: Panels,
    pub(crate) sidebar_layout: SidebarLayout,
    pub(crate) ingest_options: IngestOptions,
    pub(crate) active_template: Option<PathBuf>,
    pub(crate) thumbnails_per_row: ThumbnailsPerRow,
    pub(crate) upload_queue: Vec<(QueuedUploadKey, SavedJob)>,
    pub(crate) upload_marks: Vec<(PathBuf, SendAttempt)>,
}

#[derive(Debug)]
pub(crate) enum Change {
    FolderHistory(FolderHistory),
    FolderViews(Vec<SavedFolderView>),
    RecentTemplates(RecentTemplates),
    DialogFolders(DialogFolders),
    LastDestination(String),
    Panels(Panels),
    SidebarLayout(SidebarLayout),
    IngestOptions(IngestOptions),
    ActiveTemplate(Option<PathBuf>),
    ThumbnailsPerRow(ThumbnailsPerRow),
    UploadQueue(ChangedJobs),
    UploadMarks(Vec<MarkWrite>),
}

#[derive(Default)]
pub(super) struct ListsAsLastSaved {
    folder_history: FolderHistoryRows,
    templates: TemplateRows,
}

impl Change {
    pub(super) fn on_top_of(self, older: Change) -> Change {
        match (older, self) {
            (Change::FolderViews(mut views), Change::FolderViews(newer)) => {
                views.retain(|kept| {
                    let is_replaced =
                        |view: &SavedFolderView| view.viewed_folders() == kept.viewed_folders();
                    !newer.iter().any(is_replaced)
                });
                views.extend(newer);
                Change::FolderViews(views)
            }
            (Change::UploadQueue(mut jobs), Change::UploadQueue(newer)) => {
                jobs.extend(newer);
                Change::UploadQueue(jobs)
            }
            (Change::UploadMarks(mut marks), Change::UploadMarks(newer)) => {
                marks.extend(newer);
                Change::UploadMarks(marks)
            }
            (_, newer) => newer,
        }
    }
}

pub(super) struct Records {
    database: StateDatabase,
    known: ListsAsLastSaved,
}

impl Records {
    pub(super) fn load(mut database: StateDatabase) -> Result<(Self, SavedState), StateError> {
        let known = ListsAsLastSaved {
            folder_history: database.folder_history()?,
            templates: database.templates()?,
        };
        let saved = SavedState {
            folder_history: folder_history_of(&known.folder_history),
            folder_views_oldest_first: (database.folder_views_oldest_first()?.iter())
                .filter_map(|view| decoded(view))
                .collect(),
            recent_templates: RecentTemplates {
                recent: known.templates.recent.clone(),
                forgotten: known.templates.forgotten.clone(),
            },
            dialog_folders: dialog_folders_of(database.dialog_folders()?),
            last_destination: database.last_destination()?,
            panels: decoded_or_default(database.panels()?),
            sidebar_layout: decoded_or_default(database.sidebar_layout()?),
            ingest_options: decoded_or_default(database.ingest_options()?),
            active_template: database.active_template()?,
            thumbnails_per_row: (database.thumbnails_per_row()?)
                .map(ThumbnailsPerRow::new)
                .unwrap_or_default(),
            upload_queue: (database.queued_uploads()?.into_iter())
                .filter_map(|row| Some((row.key, decoded(&row.upload)?)))
                .collect(),
            upload_marks: (database
                .sends_keeping_newest(KEPT_UPLOAD_MARKS)?
                .into_iter())
            .map(photo_and_attempt_of)
            .collect(),
        };
        Ok((Self { database, known }, saved))
    }

    pub(super) fn save(&mut self, change: &Change) -> Result<(), SaveError> {
        self.database
            .write(|writing| write(writing, change, &self.known))?;
        self.known.note(change)?;
        Ok(())
    }
}

impl ListsAsLastSaved {
    fn note(&mut self, change: &Change) -> Result<(), toml::ser::Error> {
        match change {
            Change::FolderHistory(history) => self.folder_history = folder_history_rows(history)?,
            Change::RecentTemplates(templates) => self.templates = template_rows(templates),
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn write(
    writing: &Writing<'_>,
    change: &Change,
    known: &ListsAsLastSaved,
) -> Result<(), SaveError> {
    match change {
        Change::FolderHistory(history) => {
            writing.change_folder_history(&known.folder_history, &folder_history_rows(history)?)?;
        }
        Change::FolderViews(views) => {
            writing.keep_folder_views(&folder_view_rows(views)?, KEPT_FOLDER_VIEWS)?;
        }
        Change::RecentTemplates(templates) => {
            writing.change_templates(&known.templates, &template_rows(templates))?;
        }
        Change::DialogFolders(folders) => write_dialog_folders(writing, folders)?,
        Change::LastDestination(name) => writing.set_last_destination(name)?,
        Change::Panels(panels) => writing.set_panels(&toml::to_string(panels)?)?,
        Change::SidebarLayout(layout) => writing.set_sidebar_layout(&toml::to_string(layout)?)?,
        Change::IngestOptions(options) => writing.set_ingest_options(&toml::to_string(options)?)?,
        Change::ActiveTemplate(template) => writing.set_active_template(template.as_deref())?,
        Change::ThumbnailsPerRow(per_row) => writing.set_thumbnails_per_row(per_row.count())?,
        Change::UploadQueue(jobs) => write_changed_jobs(writing, jobs)?,
        Change::UploadMarks(marks) => write_marks(writing, marks)?,
    }
    Ok(())
}

fn write_changed_jobs(writing: &Writing<'_>, jobs: &ChangedJobs) -> Result<(), SaveError> {
    for (key, job) in jobs {
        match job {
            Some(job) => writing.keep_queued_upload(*key, &toml::to_string(job)?)?,
            None => writing.forget_queued_upload(*key)?,
        }
    }
    Ok(())
}

fn write_marks(writing: &Writing<'_>, marks: &[MarkWrite]) -> Result<(), StateError> {
    for mark in marks {
        match mark {
            MarkWrite::Add { photo, attempt } => writing.add_send(&send_row(photo, attempt))?,
            MarkWrite::Forget { photo } => writing.forget_sends_of(photo)?,
            MarkWrite::Move { from, to } => writing.move_sends(from, to)?,
        }
    }
    Ok(())
}

fn send_row(photo: &Path, attempt: &SendAttempt) -> SendRow {
    let details = attempt.details.as_ref();
    SendRow {
        photo: photo.to_owned(),
        was_sent: attempt.outcome == KeptMark::Sent,
        finished_at: details.map(|details| details.finished_at.timestamp()),
        destination: details.map(|details| details.destination.to_string()),
    }
}

fn photo_and_attempt_of(row: SendRow) -> (PathBuf, SendAttempt) {
    let outcome = match row.was_sent {
        true => KeptMark::Sent,
        false => KeptMark::Failed,
    };
    let finished_at = (row.finished_at).and_then(|seconds| DateTime::from_timestamp(seconds, 0));
    let details =
        (finished_at.zip(row.destination)).map(|(finished_at, destination)| SendDetails {
            finished_at,
            destination: destination.into(),
        });
    (row.photo, SendAttempt { outcome, details })
}

fn folder_history_rows(history: &FolderHistory) -> Result<FolderHistoryRows, toml::ser::Error> {
    Ok(FolderHistoryRows {
        recent_folders: history.recent_folders.clone(),
        folders_by_recency: history.folders_by_recency.clone(),
        views_by_recency: encoded(&history.views_by_recency)?,
        views_hidden_from_the_switcher: encoded(&history.views_hidden_from_the_switcher)?,
    })
}

fn folder_history_of(rows: &FolderHistoryRows) -> FolderHistory {
    let viewed = |views: &[String]| -> Vec<ViewedFolders> {
        views.iter().filter_map(|view| decoded(view)).collect()
    };
    FolderHistory {
        recent_folders: rows.recent_folders.clone(),
        folders_by_recency: rows.folders_by_recency.clone(),
        views_by_recency: viewed(&rows.views_by_recency),
        views_hidden_from_the_switcher: viewed(&rows.views_hidden_from_the_switcher),
    }
    .with_folders_resolved_and_listed_once()
}

fn folder_view_rows(views: &[SavedFolderView]) -> Result<Vec<FolderViewRow>, toml::ser::Error> {
    views
        .iter()
        .map(|view| {
            Ok(FolderViewRow {
                folders: view.viewed_folders().identity(),
                view: toml::to_string(view)?,
            })
        })
        .collect()
}

fn template_rows(templates: &RecentTemplates) -> TemplateRows {
    TemplateRows {
        recent: templates.recent.clone(),
        forgotten: templates.forgotten.clone(),
    }
}

fn write_dialog_folders(writing: &Writing<'_>, folders: &DialogFolders) -> Result<(), StateError> {
    let places = [
        (FOLDERS_DIALOG, &folders.folders),
        (SETUP_FILES_DIALOG, &folders.setup_files),
    ];
    for (place, folder) in places {
        if let Some(folder) = folder {
            writing.set_dialog_folder(place, folder)?;
        }
    }
    Ok(())
}

fn dialog_folders_of(rows: Vec<(String, PathBuf)>) -> DialogFolders {
    let mut folders = DialogFolders::default();
    for (place, folder) in rows {
        match place.as_str() {
            FOLDERS_DIALOG => folders.folders = Some(folder),
            SETUP_FILES_DIALOG => folders.setup_files = Some(folder),
            _ => {}
        }
    }
    folders
}

fn encoded<Record: Serialize>(records: &[Record]) -> Result<Vec<String>, toml::ser::Error> {
    records.iter().map(toml::to_string).collect()
}

fn decoded<Record: DeserializeOwned>(text: &str) -> Option<Record> {
    toml::from_str(text)
        .inspect_err(|failure| eprintln!("saved state: skipping a row: {failure}"))
        .ok()
}

fn decoded_or_default<Record: DeserializeOwned + Default>(text: Option<String>) -> Record {
    text.and_then(|text| decoded(&text)).unwrap_or_default()
}
