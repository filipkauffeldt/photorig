use std::path::{Path, PathBuf};
use std::time::SystemTime;

use photorig_core::file_replacement;
pub(crate) use photorig_core::file_replacement::set_aside_as_bad;
use photorig_transfer::PresetFile;

use crate::error::AppError;
use crate::keymap_file::starter_keymap_toml;
use crate::saved_state::OldSettingsState;
use crate::settings::{self, Settings, SettingsError};

const SETTINGS_FILE: &str = "settings.toml";
const KEYMAP_FILE: &str = "keymap.toml";
const SIDEBAR_LAYOUT_FILE: &str = "sidebar.toml";
const INGEST_LEDGER_FILE: &str = "ingest-ledger.sqlite";
const UPLOAD_PRESETS_FILE: &str = "upload-presets.toml";
const KNOWN_HOSTS_FILE: &str = "known_hosts";
const TEMPLATES_FOLDER: &str = "templates";
const CRASH_LOGS_FOLDER: &str = "crashes";
const UPLOAD_QUEUE_FILE: &str = "upload-queue.toml";
const UPLOAD_MARKS_FILE: &str = "upload-marks.txt";
const FOLDER_VIEWS_FILE: &str = "folder-views.toml";
const STATE_DATABASE_FILE: &str = "state.sqlite";

#[derive(Debug, Clone, Default)]
pub(crate) struct ConfigFiles {
    pub(crate) settings: Option<PathBuf>,
    settings_save_blocked: Option<String>,
    pub(crate) keymap: Option<PathBuf>,
    pub(crate) sidebar_layout: Option<PathBuf>,
    pub(crate) ingest_ledger: Option<PathBuf>,
    pub(crate) upload_presets: Option<PathBuf>,
    pub(crate) known_hosts: Option<PathBuf>,
    pub(crate) templates: Option<PathBuf>,
    pub(crate) crash_logs: Option<PathBuf>,
    pub(crate) upload_queue: Option<PathBuf>,
    pub(crate) upload_marks: Option<PathBuf>,
    pub(crate) folder_views: Option<PathBuf>,
    pub(crate) state_database: Option<PathBuf>,
    pub(crate) writable: bool,
}

impl ConfigFiles {
    pub(crate) fn in_directory(directory: &Path, writable: bool) -> Self {
        Self {
            settings: Some(directory.join(SETTINGS_FILE)),
            settings_save_blocked: None,
            keymap: Some(directory.join(KEYMAP_FILE)),
            sidebar_layout: Some(directory.join(SIDEBAR_LAYOUT_FILE)),
            ingest_ledger: Some(directory.join(INGEST_LEDGER_FILE)),
            upload_presets: Some(directory.join(UPLOAD_PRESETS_FILE)),
            known_hosts: Some(directory.join(KNOWN_HOSTS_FILE)),
            templates: Some(directory.join(TEMPLATES_FOLDER)),
            crash_logs: Some(crash_log_folder(directory)),
            upload_queue: Some(directory.join(UPLOAD_QUEUE_FILE)),
            upload_marks: Some(directory.join(UPLOAD_MARKS_FILE)),
            folder_views: Some(directory.join(FOLDER_VIEWS_FILE)),
            state_database: Some(directory.join(STATE_DATABASE_FILE)),
            writable,
        }
    }

    pub(crate) fn load_settings(&self) -> Result<Settings, SettingsError> {
        match &self.settings {
            Some(path) => settings::load(path),
            None => Ok(Settings::default()),
        }
    }

    pub(crate) fn old_state_in(
        &self,
        settings: &Settings,
    ) -> Result<OldSettingsState, SettingsError> {
        OldSettingsState::from_keys(settings.state_once_kept_here.clone()).map_err(|source| {
            SettingsError::Invalid {
                path: self.settings.clone().unwrap_or_default(),
                message: source.to_string(),
            }
        })
    }

    pub(crate) fn writable_settings_path(&self) -> Option<PathBuf> {
        self.settings.clone().filter(|_| self.writable)
    }

    pub(crate) fn settings_save_blocked_reason(&self) -> Option<&str> {
        self.settings_save_blocked.as_deref()
    }

    pub(crate) fn block_saving_settings(&mut self, reason: String) {
        self.settings = None;
        if self.writable {
            self.settings_save_blocked = Some(reason);
        }
    }

    pub(crate) fn set_aside_damaged_settings(&self) -> Option<std::io::Result<PathBuf>> {
        let path = self.settings.as_deref().filter(|_| self.writable)?;
        Some(set_aside_as_bad(path))
    }

    pub(crate) fn load_upload_presets(
        &self,
    ) -> Result<PresetFile, photorig_transfer::TransferError> {
        match &self.upload_presets {
            Some(path) => PresetFile::load(path),
            None => Ok(PresetFile::default()),
        }
    }

    pub(crate) fn set_aside_unreadable_upload_presets(&self) -> Option<std::io::Result<PathBuf>> {
        let path = self.upload_presets.as_deref().filter(|_| self.writable)?;
        Some(set_aside_as_bad(path))
    }

    pub(crate) fn save_upload_presets(&self, presets: &PresetFile) -> Result<(), AppError> {
        self.write(self.upload_presets.as_deref(), &presets.to_toml())
    }

    pub(crate) fn read_keymap(&self) -> Option<String> {
        std::fs::read_to_string(self.keymap.as_deref()?).ok()
    }

    pub(crate) fn keymap_modified_at(&self) -> Option<SystemTime> {
        std::fs::metadata(self.keymap.as_deref()?)
            .and_then(|metadata| metadata.modified())
            .ok()
    }

    pub(crate) fn save_keymap(&self, keymap_toml: &str) -> Result<(), AppError> {
        self.write(self.keymap.as_deref(), keymap_toml)
    }

    pub(crate) fn keymap_ready_to_edit(&self) -> Result<Option<PathBuf>, AppError> {
        let Some(path) = self.keymap.clone() else {
            return Ok(None);
        };
        if !path.exists() {
            self.write(Some(&path), starter_keymap_toml())?;
        }
        Ok(Some(path))
    }

    pub(crate) fn back_up_keymap(&self) -> Result<(), AppError> {
        let Some(path) = self
            .keymap
            .as_deref()
            .filter(|path| self.writable && path.exists())
        else {
            return Ok(());
        };
        let backup = path.with_extension("toml.bak");
        std::fs::copy(path, &backup)
            .map(drop)
            .map_err(|source| AppError::WriteFile {
                path: backup,
                source,
            })
    }

    pub(crate) fn ingest_log_folder(&self) -> Option<PathBuf> {
        let settings = self.settings.as_deref()?.parent()?;
        self.writable.then(|| settings.join("logs"))
    }

    fn write(&self, path: Option<&Path>, contents: &str) -> Result<(), AppError> {
        let Some(path) = path.filter(|_| self.writable) else {
            return Ok(());
        };
        write_file(path, contents)
    }
}

pub(crate) fn write_file(path: &Path, contents: &str) -> Result<(), AppError> {
    replace_file(path, contents).map_err(|source| AppError::WriteFile {
        path: path.to_owned(),
        source,
    })
}

pub(crate) fn save_settings_to(path: &Path, settings: &Settings) -> Result<(), AppError> {
    let settings_toml = settings
        .to_toml()
        .map_err(|source| AppError::EncodeSettings { source })?;
    write_file(path, &settings_toml)
}

pub(crate) fn crash_log_folder(config_directory: &Path) -> PathBuf {
    config_directory.join(CRASH_LOGS_FOLDER)
}

pub(crate) fn default_directory() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("photorig"))
}

pub(crate) fn replace_file(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    file_replacement::replace_file(path, contents.as_bytes())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_symlinked_file_writes_through_the_link() {
        let folder = tempfile::tempdir().unwrap();
        let dotfile = folder.path().join("dotfiles-keymap.toml");
        let link = folder.path().join("keymap.toml");
        std::fs::write(&dotfile, "old").unwrap();
        std::os::unix::fs::symlink(&dotfile, &link).unwrap();

        replace_file(&link, "new").unwrap();

        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&dotfile).unwrap(), "new");
    }
}
