use std::path::{Path, PathBuf};

use crate::capture::{CaptureFacts, read_header_facts};
use crate::copy::name_for_file;
use crate::destination::file_path;
use crate::filters::{CardFileCount, IngestFilters, counted_shots};
use crate::listing::{SourceFile, list_shots_in_filename_order};
use crate::naming::Layout;
use crate::{Card, IngestError};

const FIRST_SEQUENCE_NUMBER: u32 = 1;

#[derive(Debug, Clone)]
pub struct FirstFile {
    file: SourceFile,
    card_label: String,
    facts: CaptureFacts,
}

#[derive(Debug, Clone)]
pub struct CardSurvey {
    pub count: CardFileCount,
    pub first_file: Option<FirstFile>,
}

impl FirstFile {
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

pub fn survey_card(card: &Card, filters: &IngestFilters) -> Result<CardSurvey, IngestError> {
    let shots = list_shots_in_filename_order(card.root())?;
    let count = counted_shots(&shots, filters);
    let first_file = shots
        .iter()
        .find(|shot| filters.keeps_shot(shot))
        .map(|shot| FirstFile {
            file: shot.primary.clone(),
            card_label: card.label().to_owned(),
            facts: read_header_facts(shot.primary.kind, &shot.primary.path),
        });
    Ok(CardSurvey { count, first_file })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card_with(files: &[&str]) -> (tempfile::TempDir, Card) {
        let root = tempfile::tempdir().unwrap();
        for name in files {
            let path = root.path().join("DCIM/100NIKON").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"not a picture").unwrap();
        }
        let card = Card::open(root.path()).unwrap();
        (root, card)
    }

    #[test]
    fn the_first_file_lands_in_the_destination_under_its_camera_name() {
        let (_root, card) = card_with(&["DSC_0002.NEF", "DSC_0001.NEF"]);
        let survey = survey_card(&card, &IngestFilters::default()).unwrap();

        let landing = survey
            .first_file
            .unwrap()
            .destination_in(&Layout::default(), Path::new("/photos/match"));

        assert_eq!(landing, Path::new("/photos/match/DSC_0001.NEF"));
    }

    #[test]
    fn the_folder_template_puts_the_first_file_in_a_subfolder() {
        let (_root, card) = card_with(&["DSC_0001.NEF"]);
        let survey = survey_card(&card, &IngestFilters::default()).unwrap();
        let layout = Layout::keeping_camera_names("{card}").unwrap();

        let landing = survey
            .first_file
            .unwrap()
            .destination_in(&layout, Path::new("/photos"));

        let folder_name = card.label();
        assert_eq!(
            landing,
            Path::new("/photos").join(folder_name).join("DSC_0001.NEF")
        );
    }

    #[test]
    fn a_card_without_files_has_no_first_file() {
        let (_root, card) = card_with(&[]);

        let survey = survey_card(&card, &IngestFilters::default()).unwrap();

        assert!(survey.first_file.is_none());
        assert_eq!(survey.count, CardFileCount::default());
    }
}
