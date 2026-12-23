use std::path::Path;

use photorig_core::path::display_path;
use photorig_state::{OpenedStateDatabase, StateDatabase, open_or_start_over};

use super::import::{OldSettingsState, OldSources, import, is_still_to_import_settings};
use super::records::{Records, SaveError, SavedState};
use super::writer::StateWriter;
use crate::config_files::ConfigFiles;
use crate::error::describe;
use crate::problem::Problem;

pub(crate) enum StateAtStart {
    // A headless or bench run without its own config directory leaves the user's database alone.
    NotKept,
    Opened(OpenedStateDatabase),
    Unavailable(SaveError),
}

pub(crate) struct RestoredState {
    pub(crate) saved: SavedState,
    pub(crate) writer: StateWriter,
    pub(crate) has_taken_the_settings_state: bool,
    pub(crate) problem: Option<Problem>,
}

impl RestoredState {
    fn without_saving(problem: Option<Problem>) -> Self {
        Self {
            saved: SavedState::default(),
            writer: StateWriter::default(),
            has_taken_the_settings_state: false,
            problem,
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

    // `old_settings` is `None` when the settings file could not be read.
    pub(crate) fn import_and_load(
        self,
        config: &ConfigFiles,
        old_settings: Option<OldSettingsState>,
    ) -> RestoredState {
        let opened = match self {
            Self::NotKept => return RestoredState::without_saving(None),
            Self::Unavailable(failure) => {
                return RestoredState::without_saving(Some(state_not_saved(&failure)));
            }
            Self::Opened(opened) => opened,
        };
        let old = OldSources {
            settings: old_settings,
            sidebar_layout: config.sidebar_layout.clone(),
            folder_views: config.folder_views.clone(),
        };
        let damaged = opened.damaged_one_kept_as.as_deref().map(state_was_damaged);
        match restore(opened.database, old) {
            Ok(restored) => RestoredState {
                problem: damaged,
                ..restored
            },
            Err(failure) => RestoredState::without_saving(Some(state_not_saved(&failure))),
        }
    }
}

fn restore(mut database: StateDatabase, old: OldSources) -> Result<RestoredState, SaveError> {
    import(&mut database, old)?;
    let has_taken_the_settings_state = !is_still_to_import_settings(&database);
    let (records, saved) = Records::load(database)?;
    let writer = StateWriter::start(records).map_err(SaveError::NoWriter)?;
    Ok(RestoredState {
        saved,
        writer,
        has_taken_the_settings_state,
        problem: None,
    })
}

fn state_not_saved(failure: &SaveError) -> Problem {
    let outcome = "Changes to folders, views and panels will not be saved.";
    Problem::new(
        "State not saved",
        format!("{}. {outcome}", describe(failure)),
    )
}

fn state_was_damaged(kept: &Path) -> Problem {
    Problem::new(
        "Saved state was damaged",
        format!("It was kept as {}.", display_path(kept)),
    )
}
