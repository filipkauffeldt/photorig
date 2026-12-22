use std::path::Path;

use photorig_core::ImageRecord;

#[derive(Debug, Clone, Copy)]
pub struct FileForMetadata<'a> {
    pub record: &'a ImageRecord,
    pub destination: &'a Path,
    pub sequence_number: u32,
    pub bytes: &'a [u8],
    pub card_sidecar: Option<&'a [u8]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataOutput {
    Unchanged,
    Sidecar(Vec<u8>),
    RewrittenFile(Vec<u8>),
    RewrittenFileAndCardSidecar {
        file: Vec<u8>,
        card_sidecar: Vec<u8>,
    },
    Skipped(String),
}

pub type MetadataWriter =
    Box<dyn Fn(FileForMetadata) -> Result<MetadataOutput, String> + Send + Sync>;
