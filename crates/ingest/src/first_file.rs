use std::path::{Path, PathBuf};

use crate::capture::{CaptureFacts, read_header_facts};
use crate::copy::name_for_file;
use crate::destination::file_path;
use crate::listing::{Shot, SourceFile};
use crate::naming::Layout;

const FIRST_SEQUENCE_NUMBER: u32 = 1;

#[derive(Debug, Clone)]
pub struct FirstFile {
    file: SourceFile,
    card_label: String,
    facts: CaptureFacts,
}

impl FirstFile {
    pub(crate) fn read_from(shot: &Shot, card_label: &str) -> Self {
        Self {
            file: shot.primary.clone(),
            card_label: card_label.to_owned(),
            facts: read_header_facts(shot.primary.kind, &shot.primary.path),
        }
    }

    pub fn destination_in(&self, layout: &Layout, destination: &Path) -> PathBuf {
        let name = name_for_file(
            layout,
            &self.card_label,
            &self.file,
            FIRST_SEQUENCE_NUMBER,
            &self.facts,
        );
        file_path(
            &destination.join(name.folder),
            &name.wanted_stem,
            &self.file.extension(),
        )
    }
}
