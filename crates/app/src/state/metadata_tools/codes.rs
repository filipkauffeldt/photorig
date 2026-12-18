use std::path::PathBuf;

use photorig_meta::MetaError;

use super::MetadataTools;
use crate::metadata::CodeTables;

impl MetadataTools {
    pub(crate) fn codes(&self) -> &CodeTables {
        &self.codes
    }

    pub(crate) fn has_code_files(&self) -> bool {
        !self.codes.loaded().is_empty()
    }

    pub(in crate::state) fn load_code_files(&mut self, files: Vec<PathBuf>) {
        self.codes = CodeTables::from_files(files);
    }

    pub(in crate::state) fn reload_code_tables(&mut self) -> Vec<MetaError> {
        self.codes.reload_if_changed()
    }
}
