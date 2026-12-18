use photorig_core::MetadataFields;
use photorig_meta::FieldSelection;

#[derive(Debug, Clone)]
pub(crate) struct CopiedMetadata {
    pub(crate) fields: MetadataFields,
    pub(crate) selection: FieldSelection,
}
