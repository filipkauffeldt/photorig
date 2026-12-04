use std::collections::HashSet;
use std::path::PathBuf;

use crate::filters::{CardFileCount, IngestFilters, ShotKind, shot_is_locked};
use crate::first_file::FirstFile;
use crate::ledger::{FileKey, read_which_shots_are_ingested};
use crate::listing::{Shot, list_shots_in_filename_order};
use crate::session::{file_keys, resolved_path};
use crate::{Card, IngestError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestHistory {
    pub ledger_path: PathBuf,
    pub destination: PathBuf,
}

#[derive(Debug, Clone)]
pub struct SurveyedShot {
    pub kind: ShotKind,
    pub locked: bool,
    pub already_ingested: bool,
    pub files: u32,
    pub bytes: u64,
    pub first_file: Option<FirstFile>,
}

impl SurveyedShot {
    fn is_copied_with(&self, filters: &IngestFilters) -> bool {
        let skipped = filters.skip_ingested && self.already_ingested;
        filters.keeps(self.kind, self.locked) && !skipped
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopySelection {
    pub count: CardFileCount,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CardSurvey {
    shots: Vec<SurveyedShot>,
}

impl CardSurvey {
    pub fn of_shots_in_filename_order(shots: Vec<SurveyedShot>) -> Self {
        Self { shots }
    }

    pub fn selection(&self, filters: &IngestFilters) -> CopySelection {
        CopySelection {
            count: CardFileCount {
                total: self.shots.iter().map(|shot| shot.files).sum(),
                kept: self.copied_with(filters).map(|shot| shot.files).sum(),
            },
            bytes: self.copied_with(filters).map(|shot| shot.bytes).sum(),
        }
    }

    pub fn first_file(&self, filters: &IngestFilters) -> Option<&FirstFile> {
        self.copied_with(filters)
            .find_map(|shot| shot.first_file.as_ref())
    }

    fn copied_with(&self, filters: &IngestFilters) -> impl Iterator<Item = &SurveyedShot> {
        self.shots
            .iter()
            .filter(|shot| shot.is_copied_with(filters))
    }
}

pub fn survey_card(
    card: &Card,
    history: Option<&IngestHistory>,
) -> Result<CardSurvey, IngestError> {
    let shots = list_shots_in_filename_order(card.root())?;
    let already_ingested = find_already_ingested(card, &shots, history)?;
    let mut surveyed = describe_shots(&shots, already_ingested);
    read_first_file_of_each_filterable_group(card, &shots, &mut surveyed);
    Ok(CardSurvey::of_shots_in_filename_order(surveyed))
}

fn find_already_ingested(
    card: &Card,
    shots: &[Shot],
    history: Option<&IngestHistory>,
) -> Result<Vec<bool>, IngestError> {
    let Some(history) = history.filter(|history| history.ledger_path.exists()) else {
        return Ok(vec![false; shots.len()]);
    };
    let keys: Vec<Vec<FileKey>> = shots.iter().map(|shot| file_keys(card, shot)).collect();
    read_which_shots_are_ingested(
        &history.ledger_path,
        &resolved_path(&history.destination)?,
        &keys,
    )
}

fn describe_shots(shots: &[Shot], already_ingested: Vec<bool>) -> Vec<SurveyedShot> {
    shots
        .iter()
        .zip(already_ingested)
        .map(|(shot, already_ingested)| SurveyedShot {
            kind: ShotKind::of(shot),
            locked: shot_is_locked(shot),
            already_ingested,
            files: shot.files().count() as u32,
            bytes: shot.total_bytes(),
            first_file: None,
        })
        .collect()
}

fn read_first_file_of_each_filterable_group(
    card: &Card,
    shots: &[Shot],
    surveyed: &mut [SurveyedShot],
) {
    let mut groups_seen = HashSet::new();
    for (shot, described) in shots.iter().zip(surveyed) {
        let group = (described.kind, described.locked, described.already_ingested);
        if groups_seen.insert(group) {
            described.first_file = Some(FirstFile::read_from(shot, card.label()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc;

    use super::*;
    use crate::filters::FileTypes;
    use crate::naming::Layout;
    use crate::{IngestPlan, IngestSession};

    fn card_with(files: &[(&str, usize)]) -> (tempfile::TempDir, Card) {
        let root = tempfile::tempdir().unwrap();
        for &(name, size) in files {
            write(root.path(), name, size);
        }
        let card = Card::open(root.path()).unwrap();
        (root, card)
    }

    fn write(card_root: &Path, name: &str, size: usize) {
        let path = card_root.join("DCIM/100NIKON").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0; size]).unwrap();
    }

    fn of_types(file_types: FileTypes) -> IngestFilters {
        IngestFilters {
            file_types,
            ..IngestFilters::default()
        }
    }

    fn kept_files_and_bytes(survey: &CardSurvey, filters: &IngestFilters) -> (u32, u64) {
        let selection = survey.selection(filters);
        (selection.count.kept, selection.bytes)
    }

    fn ingest(card: &Card, history: &IngestHistory) {
        let (events, received) = mpsc::sync_channel(1);
        let draining = std::thread::spawn(move || received.iter().count());
        let plan = IngestPlan::new(history.destination.clone(), history.ledger_path.clone());
        let mut session = IngestSession::start(plan, events).unwrap();
        assert!(session.add_cards(vec![card.clone()]).is_empty());
        session.finish();
        draining.join().unwrap();
    }

    #[test]
    fn counts_and_sizes_the_same_files_under_each_file_type() {
        let (_root, card) = card_with(&[
            ("DSC_0001.NEF", 1000),
            ("DSC_0001.JPG", 200),
            ("DSC_0002.NEF", 3000),
            ("DSC_0003.JPG", 40),
        ]);

        let survey = survey_card(&card, None).unwrap();

        let under = |file_types| kept_files_and_bytes(&survey, &of_types(file_types));
        assert_eq!(under(FileTypes::All), (4, 4240));
        assert_eq!(under(FileTypes::Raw), (3, 4200));
        assert_eq!(under(FileTypes::Jpeg), (1, 40));
        assert_eq!(survey.selection(&of_types(FileTypes::Jpeg)).count.total, 4);
    }

    #[test]
    fn leaves_out_files_already_ingested_to_that_destination_unless_asked_to_copy_them() {
        let (root, card) = card_with(&[("DSC_0001.NEF", 1000)]);
        let output = tempfile::tempdir().unwrap();
        let history = IngestHistory {
            ledger_path: output.path().join("ledger.sqlite"),
            destination: output.path().join("match"),
        };
        ingest(&card, &history);
        write(root.path(), "DSC_0002.NEF", 30);
        let elsewhere = IngestHistory {
            destination: output.path().join("other match"),
            ..history.clone()
        };

        let survey = survey_card(&card, Some(&history)).unwrap();
        let survey_elsewhere = survey_card(&card, Some(&elsewhere)).unwrap();

        let skipping = IngestFilters::default();
        let copying_again = IngestFilters {
            skip_ingested: false,
            ..IngestFilters::default()
        };
        assert_eq!(kept_files_and_bytes(&survey, &skipping), (1, 30));
        assert_eq!(kept_files_and_bytes(&survey, &copying_again), (2, 1030));
        assert_eq!(
            kept_files_and_bytes(&survey_elsewhere, &skipping),
            (2, 1030)
        );
    }

    #[test]
    fn surveying_before_the_first_ingest_creates_no_ledger() {
        let (_root, card) = card_with(&[("DSC_0001.NEF", 10)]);
        let output = tempfile::tempdir().unwrap();
        let history = IngestHistory {
            ledger_path: output.path().join("ledger.sqlite"),
            destination: output.path().join("match"),
        };

        survey_card(&card, Some(&history)).unwrap();

        assert!(!history.ledger_path.exists());
    }

    #[test]
    fn the_first_file_lands_in_the_destination_under_its_camera_name() {
        let (_root, card) = card_with(&[("DSC_0002.NEF", 1), ("DSC_0001.NEF", 1)]);
        let survey = survey_card(&card, None).unwrap();

        let landing = survey
            .first_file(&IngestFilters::default())
            .unwrap()
            .destination_in(&Layout::default(), Path::new("/photos/match"));

        assert_eq!(landing, Path::new("/photos/match/DSC_0001.NEF"));
    }

    #[test]
    fn the_first_file_follows_the_filters() {
        let (_root, card) = card_with(&[("DSC_0001.NEF", 1), ("DSC_0002.JPG", 1)]);
        let survey = survey_card(&card, None).unwrap();

        let landing = survey
            .first_file(&of_types(FileTypes::Jpeg))
            .unwrap()
            .destination_in(&Layout::default(), Path::new("/photos"));

        assert_eq!(landing, Path::new("/photos/DSC_0002.JPG"));
    }

    #[test]
    fn the_folder_template_puts_the_first_file_in_a_subfolder() {
        let (_root, card) = card_with(&[("DSC_0001.NEF", 1)]);
        let survey = survey_card(&card, None).unwrap();
        let layout = Layout::keeping_camera_names("{card}").unwrap();

        let landing = survey
            .first_file(&IngestFilters::default())
            .unwrap()
            .destination_in(&layout, Path::new("/photos"));

        assert_eq!(
            landing,
            Path::new("/photos").join(card.label()).join("DSC_0001.NEF")
        );
    }

    #[test]
    fn a_card_without_files_has_nothing_to_copy() {
        let (_root, card) = card_with(&[]);

        let survey = survey_card(&card, None).unwrap();

        assert!(survey.first_file(&IngestFilters::default()).is_none());
        assert_eq!(
            survey.selection(&IngestFilters::default()),
            CopySelection::default()
        );
    }
}
