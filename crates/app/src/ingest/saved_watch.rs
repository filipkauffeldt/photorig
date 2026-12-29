use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::options::IngestOptions;
use super::watched_folder::WatchedFolder;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedWatch {
    identity: String,
    label: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    template: Option<PathBuf>,
    #[serde(with = "crate::saved_path::list")]
    code_replacement_files: Vec<PathBuf>,
    options: IngestOptions,
}

impl SavedWatch {
    pub(crate) fn of(folder: &WatchedFolder) -> Self {
        Self {
            identity: folder.card.identity().to_owned(),
            label: folder.card.label().to_owned(),
            template: folder.order.template.clone(),
            code_replacement_files: folder.order.code_replacement_files.clone(),
            options: folder.order.choices(),
        }
    }
}
