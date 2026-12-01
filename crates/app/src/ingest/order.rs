use std::path::{Path, PathBuf};

use cull_ingest::{IngestPlan, Layout, TemplateError};
use cull_meta::{CodeReplacementSet, MetaError, MetadataTemplate, load_template_file};

use crate::settings::Settings;

const PREVIEW_LONG_EDGE: u32 = 640;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IngestOrder {
    pub(crate) destination: PathBuf,
    pub(crate) backup: Option<PathBuf>,
    pub(crate) folder_template: String,
    pub(crate) file_name_template: String,
    pub(crate) verify: bool,
    pub(crate) template: Option<PathBuf>,
    pub(crate) code_replacement_files: Vec<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum OrderError {
    #[error("No destination")]
    NoDestination,
    #[error("{0}")]
    Template(#[from] TemplateError),
    #[error("Backup is the destination")]
    BackupIsDestination,
    #[error("Unreadable template")]
    UnreadableMetadataTemplate(#[source] MetaError),
    #[error("No ingest ledger location")]
    NoLedger,
    #[error("Destination is on a card")]
    DestinationOnCard,
    #[error("Cannot create the destination")]
    CreateDestination(#[source] std::io::Error),
    #[error("Cannot start ingest")]
    Engine(#[source] crate::error::AppError),
}

impl IngestOrder {
    pub(crate) fn from_settings(settings: &Settings) -> Result<Self, OrderError> {
        let ingest = &settings.ingest;
        let destination = ingest
            .destination
            .clone()
            .ok_or(OrderError::NoDestination)?;
        Layout::new(&ingest.folder_template, &ingest.file_name_template)?;
        if ingest.backup.as_ref() == Some(&destination) {
            return Err(OrderError::BackupIsDestination);
        }
        Ok(Self {
            destination,
            backup: ingest.backup.clone(),
            folder_template: ingest.folder_template.clone(),
            file_name_template: ingest.file_name_template.clone(),
            verify: ingest.verify,
            template: settings.ingest_template().cloned(),
            code_replacement_files: settings.code_replacement_files.clone(),
        })
    }

    pub(crate) fn load_metadata_template(&self) -> Result<Option<MetadataTemplate>, OrderError> {
        self.template
            .as_deref()
            .map(load_template_file)
            .transpose()
            .map_err(OrderError::UnreadableMetadataTemplate)
    }

    pub(crate) fn plan(&self, ledger: &Path) -> Result<IngestPlan, OrderError> {
        let mut plan = IngestPlan::new(self.destination.clone(), ledger.to_owned());
        plan.backup = self.backup.clone();
        plan.layout = Layout::new(&self.folder_template, &self.file_name_template)?;
        plan.verify = self.verify;
        plan.preview_long_edge = PREVIEW_LONG_EDGE;
        Ok(plan)
    }
}

pub(crate) fn load_codes(files: &[PathBuf]) -> (CodeReplacementSet, Vec<MetaError>) {
    let mut tables = crate::metadata::CodeTables::from_files(files.to_vec());
    let unreadable = tables.reload_if_changed();
    (tables.set().clone(), unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        let mut settings = Settings::default();
        settings.ingest.destination = Some("/photos".into());
        settings.metadata_template = Some("/templates/match.toml".into());
        settings
    }

    #[test]
    fn applies_the_metadata_template_unless_ingest_turns_it_off_or_picks_its_own() {
        let mut settings = settings();
        let template_of =
            |settings: &Settings| IngestOrder::from_settings(settings).unwrap().template;

        assert_eq!(template_of(&settings), Some("/templates/match.toml".into()));
        settings.ingest.template = Some("/templates/press.toml".into());
        assert_eq!(template_of(&settings), Some("/templates/press.toml".into()));
        settings.ingest.apply_template = false;
        assert_eq!(template_of(&settings), None);
    }

    #[test]
    fn refuses_a_missing_destination_and_a_bad_rename_template() {
        let mut settings = settings();
        settings.ingest.file_name_template = "{nope}".into();
        assert!(matches!(
            IngestOrder::from_settings(&settings),
            Err(OrderError::Template(_))
        ));
        settings.ingest.destination = None;
        assert!(matches!(
            IngestOrder::from_settings(&settings),
            Err(OrderError::NoDestination)
        ));
    }
}
