use photorig_core::MetadataFields;
use photorig_meta::{FieldSelection, copy_metadata};

use super::MetadataTools;

#[derive(Debug, Clone)]
pub(crate) struct CopiedMetadata {
    pub(crate) fields: MetadataFields,
    pub(crate) selection: FieldSelection,
}

impl MetadataTools {
    pub(in crate::state) fn copy_fields_of(
        &mut self,
        fields: Option<&MetadataFields>,
        selection: FieldSelection,
    ) -> bool {
        self.copied_metadata = fields.map(|fields| CopiedMetadata {
            fields: copy_metadata(fields, &selection),
            selection,
        });
        self.copied_metadata.is_some()
    }

    pub(crate) fn copied_metadata(&self) -> Option<&CopiedMetadata> {
        self.copied_metadata.as_ref()
    }
}
