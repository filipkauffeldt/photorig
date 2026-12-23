use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::saved_filters::SentFilter;
use crate::state::DetailFilters;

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

impl SavedFolderView {
    pub(crate) fn viewed_folders(&self) -> ViewedFolders {
        match (self.all, self.folders.is_empty()) {
            (true, _) => ViewedFolders::All,
            (false, false) => ViewedFolders::These(FolderSet::of(self.folders.clone())),
            (false, true) => ViewedFolders::These(FolderSet::one(&self.path)),
        }
    }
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
