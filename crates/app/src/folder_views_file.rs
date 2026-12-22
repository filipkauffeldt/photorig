use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::saved_filters::SentFilter;
use crate::state::DetailFilters;

const FORMAT_VERSION: u32 = 1;
const BAD_EXTENSION: &str = "toml.bad";

#[derive(Debug, thiserror::Error)]
pub(crate) enum FolderViewsFileError {
    #[error("cannot read {}: {source}", photorig_core::path::display_path(path))]
    Unreadable {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "{} is not a readable folder state file: {message}",
        photorig_core::path::display_path(path)
    )]
    Corrupt { path: PathBuf, message: String },
    #[error(
        "{} was written by a newer PhotoRig (format {found})",
        photorig_core::path::display_path(path)
    )]
    FromANewerVersion { path: PathBuf, found: u32 },
    #[error("cannot encode the folder state: {message}")]
    Unencodable { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct FolderViewsFile {
    #[serde(default = "current_version")]
    version: u32,
    #[serde(default, rename = "folder")]
    pub(crate) folders: Vec<SavedFolderView>,
}

fn current_version() -> u32 {
    FORMAT_VERSION
}

impl FolderViewsFile {
    pub(crate) fn new(folders: Vec<SavedFolderView>) -> Self {
        Self {
            version: FORMAT_VERSION,
            folders,
        }
    }

    pub(crate) fn to_toml(&self) -> Result<String, FolderViewsFileError> {
        toml::to_string(self).map_err(|failure| FolderViewsFileError::Unencodable {
            message: failure.to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedFolderView {
    #[serde(default, skip_serializing_if = "is_unset", with = "crate::saved_path")]
    pub(crate) path: PathBuf,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "crate::saved_path::list"
    )]
    pub(crate) folders: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) all: bool,
    #[serde(default)]
    pub(crate) selected: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) anchor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cursor: Option<String>,
    #[serde(default)]
    pub(crate) photos_around_the_cursor: Vec<String>,
    #[serde(default)]
    pub(crate) compare_panes: Vec<String>,
    #[serde(default)]
    pub(crate) tags: SavedChecks,
    #[serde(default)]
    pub(crate) stars: SavedChecks,
    #[serde(default)]
    pub(crate) labels: SavedChecks,
    #[serde(default, skip_serializing_if = "SentFilter::is_any")]
    pub(crate) sent: SentFilter,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) camera: Option<String>,
    #[serde(default)]
    pub(crate) search_text: String,
    #[serde(default)]
    pub(crate) search_is_open: bool,
    #[serde(default, skip_serializing_if = "DetailFilters::is_unused")]
    pub(crate) details: DetailFilters,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) place: Option<SavedPlace>,
}

fn is_unset(path: &Path) -> bool {
    path.as_os_str().is_empty()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedChecks {
    pub(crate) enabled: bool,
    pub(crate) checked: Vec<bool>,
}

impl Default for SavedChecks {
    fn default() -> Self {
        Self {
            enabled: true,
            checked: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedPlace {
    pub(crate) photo: String,
    pub(crate) screen_y: f32,
}

pub(crate) fn load(path: &Path) -> Result<Option<FolderViewsFile>, FolderViewsFileError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(FolderViewsFileError::Unreadable {
                path: path.to_owned(),
                source,
            });
        }
    };
    let file: FolderViewsFile =
        toml::from_str(&text).map_err(|failure| FolderViewsFileError::Corrupt {
            path: path.to_owned(),
            message: failure.to_string(),
        })?;
    match file.version <= FORMAT_VERSION {
        true => Ok(Some(file)),
        false => Err(FolderViewsFileError::FromANewerVersion {
            path: path.to_owned(),
            found: file.version,
        }),
    }
}

pub(crate) fn set_aside_as_bad(path: &Path) -> std::io::Result<PathBuf> {
    let bad = path.with_extension(BAD_EXTENSION);
    std::fs::rename(path, &bad)?;
    Ok(bad)
}
