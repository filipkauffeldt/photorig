use std::path::Path;

use photorig_core::path::display_path;
use photorig_state::{OpenedStateDatabase, StateDatabase, open_or_start_over};

use super::import::{OldData, OldSettingsState, OldSources, import, is_still_to_import_settings};
use super::records::{Records, SaveError, SavedState};
use super::writer::StateWriter;
use crate::config_files::ConfigFiles;
use crate::error::describe;
use crate::problem::Problem;

pub(crate) enum StateAtStart {
    NotKept,
    Opened(OpenedStateDatabase),
    Unavailable(SaveError),
}

pub(crate) struct RestoredState {
    pub(crate) saved: SavedState,
    pub(crate) writer: StateWriter,
    pub(crate) has_taken_the_settings_state: bool,
    pub(crate) problems: Vec<Problem>,
}

impl RestoredState {
    fn without_saving(writer: StateWriter, problems: Vec<Problem>) -> Self {
        Self {
            saved: SavedState::default(),
            writer,
            has_taken_the_settings_state: false,
            problems,
        }
    }
}

impl StateAtStart {
    pub(crate) fn open_for(config: &ConfigFiles) -> Self {
        let Some(path) = config.state_database.as_deref().filter(|_| config.writable) else {
            return Self::NotKept;
        };
        match open_or_start_over(path) {
            Ok(opened) => Self::Opened(opened),
            Err(failure) => Self::Unavailable(failure.into()),
        }
    }

    pub(crate) fn is_still_to_import_settings(&self) -> bool {
        match self {
            Self::Opened(opened) => is_still_to_import_settings(&opened.database),
            Self::NotKept | Self::Unavailable(_) => false,
        }
    }

    pub(crate) fn import_and_load(
        self,
        config: &ConfigFiles,
        old_settings: OldData<OldSettingsState>,
    ) -> RestoredState {
        let opened = match self {
            Self::NotKept => {
                return RestoredState::without_saving(StateWriter::default(), Vec::new());
            }
            Self::Unavailable(failure) => return could_not_keep_state(&failure, Vec::new()),
            Self::Opened(opened) => opened,
        };
        let mut old = OldSources {
            settings: old_settings,
            sidebar_layout: config.sidebar_layout.clone(),
            folder_views: config.folder_views.clone(),
            upload_marks: config.upload_marks.clone(),
            upload_queue: config.upload_queue.clone(),
            upload_presets: config.upload_presets.clone(),
            known_hosts: config.known_hosts.clone(),
            ..OldSources::default()
        };
        let damaged = opened.damaged_one_kept_as.as_deref().map(state_was_damaged);
        let restored = restore(opened.database, &mut old);
        let mut problems: Vec<Problem> = old.problems;
        match restored {
            Ok(restored) => {
                problems.extend(damaged);
                RestoredState {
                    problems,
                    ..restored
                }
            }
            Err(failure) => could_not_keep_state(&failure, problems),
        }
    }
}

fn restore(mut database: StateDatabase, old: &mut OldSources) -> Result<RestoredState, SaveError> {
    import(&mut database, old)?;
    let has_taken_the_settings_state = !is_still_to_import_settings(&database);
    let (records, saved) = Records::load(database)?;
    let writer = StateWriter::start(records).map_err(SaveError::NoWriter)?;
    Ok(RestoredState {
        saved,
        writer,
        has_taken_the_settings_state,
        problems: Vec::new(),
    })
}

fn could_not_keep_state(failure: &SaveError, mut problems: Vec<Problem>) -> RestoredState {
    let why = describe(failure);
    let outcome = "Queued uploads, upload destinations and trusted servers are not restored, and \
        changes to folders, views, panels, ingest choices and uploads will not be saved.";
    problems.push(Problem::new("State not saved", format!("{why}. {outcome}")));
    RestoredState::without_saving(StateWriter::that_cannot_save(why), problems)
}

fn state_was_damaged(kept: &Path) -> Problem {
    Problem::new(
        "Saved state was damaged",
        format!(
            "It was kept as {}. What was saved in it, upload destinations and trusted servers \
             included, is not restored.",
            display_path(kept)
        ),
    )
}
