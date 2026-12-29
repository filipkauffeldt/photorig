use std::path::PathBuf;

use photorig_ingest::Card;
use serde::{Deserialize, Serialize};

use super::options::IngestOptions;
use super::order::{IngestOrder, OrderError};
use super::watched_folder::WatchedFolder;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedWatch {
    identity: String,
    pub(crate) label: String,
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

    pub(crate) fn card_at(&self, folder: PathBuf) -> Card {
        Card::opened_before(self.identity.clone(), self.label.clone(), folder)
    }

    pub(crate) fn order_to_resume(&self) -> Result<IngestOrder, OrderError> {
        let options = IngestOptions {
            // why: photos deleted while culling must not come back with every start
            copy_missing: false,
            ..self.options.clone()
        };
        IngestOrder::from_choices(
            &options,
            self.template.as_deref(),
            &self.code_replacement_files,
        )
    }
}
