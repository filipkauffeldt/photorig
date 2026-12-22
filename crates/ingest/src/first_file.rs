use std::path::{Path, PathBuf};

use crate::capture::{CaptureFacts, read_header_facts};
use crate::claim::candidate_stems;
use crate::copy::name_for_file;
use crate::destination::{file_path, names_in_directory, stem_is_taken_among};
use crate::listing::{Shot, SourceFile};
use crate::naming::{Layout, NameCodes};

#[derive(Debug, Clone)]
pub struct FirstFile {
    file: SourceFile,
    card_label: String,
    sequence_number: u32,
    facts: CaptureFacts,
}

impl FirstFile {
    pub(crate) fn read_from(shot: &Shot, card_label: &str, sequence_number: u32) -> Self {
        Self {
            file: shot.primary.clone(),
            card_label: card_label.to_owned(),
            sequence_number,
            facts: read_header_facts(shot.primary.kind, &shot.primary.path),
        }
    }

    pub fn destination_in(
        &self,
        layout: &Layout,
        codes: Option<&NameCodes>,
        destination: &Path,
    ) -> PathBuf {
        let name = name_for_file(
            layout,
            codes,
            &self.card_label,
            &self.file,
            self.sequence_number,
            &self.facts,
        );
        let directory = destination.join(&name.folder);
        let extension = self.file.extension();
        let stem = self.first_free_stem(&directory, &name.wanted_stem, &extension);
        file_path(&directory, &stem, &extension)
    }

    fn first_free_stem(&self, directory: &Path, wanted_stem: &str, extension: &str) -> String {
        let existing_names = names_in_directory(directory);
        let is_photo = self.file.kind.is_photo();
        candidate_stems(wanted_stem)
            .find(|stem| !stem_is_taken_among(&existing_names, stem, extension, is_photo))
            .unwrap_or_else(|| wanted_stem.to_owned())
    }
}
