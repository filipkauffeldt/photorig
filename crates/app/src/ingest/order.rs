use std::path::{Path, PathBuf};

use photorig_ingest::{
    FileTypes, IngestError, IngestFilters, IngestPlan, Layout, LockFilter, TemplateError,
};
use photorig_meta::{CodeReplacementSet, MetaError, MetadataTemplate, load_template};

use super::options::{IngestFileTypes, IngestLocks, IngestOptions};
use crate::error::describe;
use crate::problem::Problem;

const PREVIEW_LONG_EDGE: u32 = 640;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IngestOrder {
    pub(crate) destination: PathBuf,
    pub(crate) backup: Option<PathBuf>,
    pub(crate) folder_template: String,
    pub(crate) file_name_template: Option<String>,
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
    #[error("Cannot create the backup")]
    CreateBackup(#[source] std::io::Error),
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
    pub(crate) fn from_choices(
        ingest: &IngestOptions,
        active_template: Option<&Path>,
        code_replacement_files: &[PathBuf],
    ) -> Result<Self, OrderError> {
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
            folder_template: ingest.folder_template.clone(),
            file_name_template: ingest.rename.then(|| ingest.file_name_template.clone()),
            layout,
            filters: ingest.ingest_filters(),
            verify: ingest.verify,
            template: ingest
                .template_to_apply(active_template)
                .map(Path::to_owned),
            code_replacement_files: code_replacement_files.to_vec(),
        })
    }

    pub(crate) fn choices(&self) -> IngestOptions {
        let unchosen = IngestOptions::default();
        IngestOptions {
            destination: Some(self.destination.clone()),
            backup: self.backup.clone(),
            folder_template: self.folder_template.clone(),
            rename: self.file_name_template.is_some(),
            file_name_template: (self.file_name_template.clone())
                .unwrap_or(unchosen.file_name_template),
            file_types: match self.filters.file_types {
                FileTypes::All => IngestFileTypes::All,
                FileTypes::Raw => IngestFileTypes::Raw,
                FileTypes::Jpeg => IngestFileTypes::Jpeg,
            },
            locks: match self.filters.lock {
                LockFilter::All => IngestLocks::All,
                LockFilter::LockedOnly => IngestLocks::Locked,
                LockFilter::UnlockedOnly => IngestLocks::Unlocked,
            },
            rated_only: self.filters.rated_only,
            skip_ingested: self.filters.skip_ingested,
            copy_missing: self.filters.copy_missing,
            verify: self.verify,
            eject_when_done: unchosen.eject_when_done,
            apply_template: self.template.is_some(),
        }
    }

    pub(crate) fn for_watching(mut self) -> Self {
        self.filters.skip_ingested = true;
        self
    }

    pub(crate) fn needed_paths(&self) -> Vec<PathBuf> {
        std::iter::once(&self.destination)
            .chain(&self.backup)
            .chain(&self.template)
            .chain(
                self.code_replacement_files
                    .iter()
                    .filter(|_| self.uses_codes()),
            )
            .cloned()
            .collect()
    }

    fn uses_codes(&self) -> bool {
        let has_a_hot_code = |template: &String| template.contains('[');
        self.template.is_some()
            || has_a_hot_code(&self.folder_template)
            || self.file_name_template.as_ref().is_some_and(has_a_hot_code)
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

    fn options() -> IngestOptions {
        IngestOptions {
            destination: Some("/photos".into()),
            ..IngestOptions::default()
        }
    }

    fn order_of(options: &IngestOptions) -> Result<IngestOrder, OrderError> {
        IngestOrder::from_choices(options, Some(Path::new("/templates/match.toml")), &[])
    }

    #[test]
    fn applies_the_active_template_unless_ingest_turns_it_off() {
        let mut options = options();
        let template_of = |options: &IngestOptions| order_of(options).unwrap().template;

        assert_eq!(template_of(&options), Some("/templates/match.toml".into()));
        options.apply_template = false;
        assert_eq!(template_of(&options), None);
    }

    #[test]
    fn refuses_a_missing_destination_and_a_bad_rename_template() {
        let mut options = options();
        options.rename = true;
        options.file_name_template = "{nope}".into();
        assert!(matches!(order_of(&options), Err(OrderError::Template(_))));
        options.destination = None;
        assert!(matches!(order_of(&options), Err(OrderError::NoDestination)));
    }

    #[test]
    fn an_unused_rename_template_is_not_checked_and_names_stay_as_the_camera_wrote_them() {
        let mut options = options();
        options.file_name_template = "{nope}".into();

        let order = order_of(&options).unwrap();

        assert!(!order.layout.renames_files());
        options.rename = true;
        assert!(matches!(order_of(&options), Err(OrderError::Template(_))));
    }

    #[test]
    fn the_choices_of_an_order_make_the_same_order_again() {
        let chosen = IngestOptions {
            backup: Some("/backup".into()),
            folder_template: "{date}".into(),
            file_name_template: "match_{seq}".into(),
            rename: true,
            file_types: IngestFileTypes::Jpeg,
            locks: IngestLocks::Locked,
            rated_only: true,
            copy_missing: false,
            verify: false,
            ..options()
        };
        for options in [options(), chosen] {
            let order = order_of(&options).unwrap();

            assert_eq!(order_of(&order.choices()).unwrap(), order);
        }
    }

    #[test]
    fn a_code_file_is_needed_only_by_an_order_that_uses_codes() {
        let needs_codes = |options: &IngestOptions, template: Option<&Path>| {
            let codes = [PathBuf::from("/codes.txt")];
            let order = IngestOrder::from_choices(options, template, &codes).unwrap();
            order.needed_paths().contains(&codes[0])
        };
        let named_by_code = IngestOptions {
            folder_template: "[desk]".into(),
            ..options()
        };

        assert!(!needs_codes(&options(), None));
        assert!(needs_codes(&options(), Some(Path::new("/match.toml"))));
        assert!(needs_codes(&named_by_code, None));
    }

    #[test]
    fn the_filters_follow_the_settings() {
        let mut options = options();
        options.file_types = IngestFileTypes::Raw;
        options.skip_ingested = false;

        let order = order_of(&options).unwrap();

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
