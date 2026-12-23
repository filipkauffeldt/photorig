use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IngestFileTypes {
    #[default]
    All,
    Raw,
    Jpeg,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IngestLocks {
    #[default]
    All,
    Locked,
    Unlocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct IngestOptions {
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) destination: Option<PathBuf>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) backup: Option<PathBuf>,
    pub(crate) folder_template: String,
    pub(crate) file_name_template: String,
    pub(crate) rename: bool,
    pub(crate) file_types: IngestFileTypes,
    pub(crate) locks: IngestLocks,
    pub(crate) rated_only: bool,
    pub(crate) skip_ingested: bool,
    pub(crate) copy_missing: bool,
    pub(crate) verify: bool,
    pub(crate) eject_when_done: bool,
    pub(crate) apply_template: bool,
}

impl Default for IngestOptions {
    fn default() -> Self {
        Self {
            destination: None,
            backup: None,
            folder_template: String::new(),
            file_name_template: "{filename}".into(),
            rename: false,
            file_types: IngestFileTypes::default(),
            locks: IngestLocks::default(),
            rated_only: false,
            skip_ingested: true,
            copy_missing: true,
            verify: true,
            eject_when_done: false,
            apply_template: true,
        }
    }
}

impl IngestOptions {
    pub(crate) fn ingest_filters(&self) -> photorig_ingest::IngestFilters {
        photorig_ingest::IngestFilters {
            file_types: match self.file_types {
                IngestFileTypes::All => photorig_ingest::FileTypes::All,
                IngestFileTypes::Raw => photorig_ingest::FileTypes::Raw,
                IngestFileTypes::Jpeg => photorig_ingest::FileTypes::Jpeg,
            },
            lock: match self.locks {
                IngestLocks::All => photorig_ingest::LockFilter::All,
                IngestLocks::Locked => photorig_ingest::LockFilter::LockedOnly,
                IngestLocks::Unlocked => photorig_ingest::LockFilter::UnlockedOnly,
            },
            rated_only: self.rated_only,
            skip_ingested: self.skip_ingested,
            copy_missing: self.copy_missing,
        }
    }

    pub(crate) fn template_to_apply<'a>(&self, active: Option<&'a Path>) -> Option<&'a Path> {
        active.filter(|_| self.apply_template)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ingest_verifies_unless_a_saved_choice_says_otherwise() {
        let verifies = |toml_text| toml::from_str::<IngestOptions>(toml_text).unwrap().verify;

        assert!(verifies("rename = true\n"));
        assert!(!verifies("verify = false\n"));
    }
}
