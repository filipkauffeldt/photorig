use std::path::{Path, PathBuf};

use photorig_ingest::{IngestError, IngestFilters, IngestPlan, Layout, TemplateError};
use photorig_meta::{CodeReplacementSet, MetaError, MetadataTemplate, load_template};

use crate::error::describe;
use crate::problem::Problem;
use crate::settings::Settings;

const PREVIEW_LONG_EDGE: u32 = 640;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IngestOrder {
    pub(crate) destination: PathBuf,
    pub(crate) backup: Option<PathBuf>,
    pub(crate) layout: Layout,
    pub(crate) filters: IngestFilters,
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
    #[error("Destination and watched folder overlap")]
    WatchOverlaps(#[source] IngestError),
    #[error("Cannot watch the folder")]
    Watch(#[source] std::io::Error),
    #[error("Cannot create the destination")]
    CreateDestination(#[source] std::io::Error),
    #[error("Cannot start ingest")]
    Engine(#[source] crate::error::AppError),
}

impl OrderError {
    pub(crate) fn problem(&self) -> Problem {
        let summary = match self {
            Self::Template(_) => "Invalid template".to_owned(),
            named => named.to_string(),
        };
        Problem::new(summary, describe(self))
    }
}

impl IngestOrder {
    pub(crate) fn from_settings(settings: &Settings) -> Result<Self, OrderError> {
        let ingest = &settings.ingest;
        let destination = ingest
            .destination
            .clone()
            .ok_or(OrderError::NoDestination)?;
        let layout = match ingest.rename {
            true => Layout::new(&ingest.folder_template, &ingest.file_name_template)?,
            false => Layout::keeping_camera_names(&ingest.folder_template)?,
        };
        if ingest.backup.as_ref() == Some(&destination) {
            return Err(OrderError::BackupIsDestination);
        }
        Ok(Self {
            destination,
            backup: ingest.backup.clone(),
            layout,
            filters: ingest.ingest_filters(),
            verify: ingest.verify,
            template: settings.ingest_template().cloned(),
            code_replacement_files: settings.code_replacement_files.clone(),
        })
    }

    pub(crate) fn load_metadata_template(&self) -> Result<Option<MetadataTemplate>, OrderError> {
        self.template
            .as_deref()
            .map(load_template)
            .transpose()
            .map_err(OrderError::UnreadableMetadataTemplate)
    }

    pub(crate) fn plan(&self, ledger: &Path) -> Result<IngestPlan, OrderError> {
        let mut plan = IngestPlan::new(self.destination.clone(), ledger.to_owned());
        plan.backup = self.backup.clone();
        plan.layout = self.layout.clone();
        plan.filters = self.filters;
        plan.verify = self.verify;
        plan.preview_long_edge = PREVIEW_LONG_EDGE;
        plan.record_timings = true;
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
    use crate::settings::IngestFileTypes;

    fn settings() -> Settings {
        let mut settings = Settings::default();
        settings.ingest.destination = Some("/photos".into());
        settings.metadata_template = Some("/templates/match.toml".into());
        settings
    }

    #[test]
    fn applies_the_active_template_unless_ingest_turns_it_off() {
        let mut settings = settings();
        let template_of =
            |settings: &Settings| IngestOrder::from_settings(settings).unwrap().template;

        assert_eq!(template_of(&settings), Some("/templates/match.toml".into()));
        settings.ingest.apply_template = false;
        assert_eq!(template_of(&settings), None);
    }

    #[test]
    fn refuses_a_missing_destination_and_a_bad_rename_template() {
        let mut settings = settings();
        settings.ingest.rename = true;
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

    #[test]
    fn an_unused_rename_template_is_not_checked_and_names_stay_as_the_camera_wrote_them() {
        let mut settings = settings();
        settings.ingest.file_name_template = "{nope}".into();

        let order = IngestOrder::from_settings(&settings).unwrap();

        assert!(!order.layout.renames_files());
        settings.ingest.rename = true;
        assert!(matches!(
            IngestOrder::from_settings(&settings),
            Err(OrderError::Template(_))
        ));
    }

    #[test]
    fn the_filters_follow_the_settings() {
        let mut settings = settings();
        settings.ingest.file_types = IngestFileTypes::Raw;
        settings.ingest.skip_ingested = false;

        let order = IngestOrder::from_settings(&settings).unwrap();

        assert_eq!(
            order.filters,
            IngestFilters {
                file_types: photorig_ingest::FileTypes::Raw,
                lock: photorig_ingest::LockFilter::All,
                rated_only: false,
                skip_ingested: false,
                copy_missing: true,
            }
        );
    }
}
