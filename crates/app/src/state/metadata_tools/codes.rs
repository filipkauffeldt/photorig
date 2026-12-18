use super::MetadataTools;

impl MetadataTools {
    pub(crate) fn has_code_files(&self) -> bool {
        !self.codes.loaded().is_empty()
    }
}
