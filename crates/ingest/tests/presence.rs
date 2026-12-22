use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime};

use photorig_core::{FileCounts, IngestEvent};
use photorig_ingest::{
    Card, CardSummary, CopySelection, FileForMetadata, IngestFilters, IngestHistory, IngestPlan,
    IngestSession, Layout, MetadataOutput, MetadataWriter, survey_card,
};
use tempfile::TempDir;

struct Shoot {
    root: TempDir,
}

impl Shoot {
    fn with_card(files: &[(&str, &str)]) -> Self {
        let shoot = Self {
            root: tempfile::tempdir().unwrap(),
        };
        for (name, content) in files {
            shoot.shoot_another(name, content);
        }
        shoot
    }

    fn shoot_another(&self, name: &str, content: &str) {
        write_file(&self.path("card/DCIM/100NCZ_6").join(name), content);
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.path().join(relative)
    }

    fn plan(&self) -> IngestPlan {
        IngestPlan {
            layout: Layout::keeping_camera_names("").unwrap(),
            ..IngestPlan::new(self.path("destination"), self.path("ledger.sqlite"))
        }
    }

    fn plan_with_backup(&self) -> IngestPlan {
        IngestPlan {
            backup: Some(self.path("backup")),
            ..self.plan()
        }
    }

    fn ingest(&self, plan: IngestPlan) -> Ingested {
        self.ingest_card("card", plan)
    }

    fn ingest_card(&self, card: &str, plan: IngestPlan) -> Ingested {
        let (sender, events) = mpsc::sync_channel(64);
        let collecting = thread::spawn(move || events.into_iter().collect::<Vec<_>>());
        let mut session = IngestSession::start(plan, sender).unwrap();
        let card = Card::open(&self.path(card)).unwrap();
        assert!(session.add_cards(vec![card]).is_empty());
        let summary = session.finish().remove(0);
        Ingested {
            summary,
            events: collecting.join().unwrap(),
        }
    }

    fn survey(&self, plan: &IngestPlan) -> CopySelection {
        let card = Card::open(&self.path("card")).unwrap();
        survey_card(&card, Some(&history_of(plan)), &plan.filters)
            .unwrap()
            .selection(&plan.filters)
    }

    fn write(&self, relative: &str, content: &str) {
        write_file(&self.path(relative), content);
    }

    fn shot_an_hour_ago(&self, relative: &str) {
        let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(self.path(relative))
            .unwrap()
            .set_modified(an_hour_ago)
            .unwrap();
    }

    fn delete(&self, relative: &str) {
        fs::remove_file(self.path(relative)).unwrap();
    }

    fn files(&self, folder: &str) -> BTreeMap<String, String> {
        fs::read_dir(self.path(folder))
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap())
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read_to_string(entry.path()).unwrap(),
                )
            })
            .collect()
    }
}

struct Ingested {
    summary: CardSummary,
    events: Vec<IngestEvent>,
}

impl Ingested {
    fn counts(&self) -> FileCounts {
        self.summary.counts
    }

    #[cfg(unix)]
    fn failures(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter_map(|event| match event {
                IngestEvent::FileFailed { error, .. } => Some(error.as_str()),
                _ => None,
            })
            .collect()
    }
}

fn history_of(plan: &IngestPlan) -> IngestHistory {
    IngestHistory {
        ledger_path: plan.ledger_path.clone(),
        destination: plan.destination.clone(),
        backup: plan.backup.clone(),
    }
}

fn counted(copied: u32, already_there: u32, missing: u32) -> FileCounts {
    FileCounts {
        copied,
        already_there,
        missing,
        ..FileCounts::default()
    }
}

fn leaving_missing_files(plan: IngestPlan) -> IngestPlan {
    IngestPlan {
        filters: IngestFilters {
            copy_missing: false,
            ..IngestFilters::default()
        },
        ..plan
    }
}

fn writing_a_sidecar() -> MetadataWriter {
    Box::new(|_: FileForMetadata| Ok(MetadataOutput::Sidecar(b"from the template".to_vec())))
}

fn write_file(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

const PAIR_AND_CLIP: &[(&str, &str)] = &[
    ("DSC_0001.NEF", "raw one"),
    ("DSC_0001.JPG", "jpeg one"),
    ("DSC_0002.MOV", "clip two"),
];

fn names(files: &BTreeMap<String, String>) -> Vec<&str> {
    files.keys().map(String::as_str).collect()
}

#[test]
fn a_backup_added_after_the_first_ingest_receives_every_file() {
    let shoot = Shoot::with_card(PAIR_AND_CLIP);
    shoot.ingest(shoot.plan());

    shoot.ingest(shoot.plan_with_backup());

    assert_eq!(shoot.files("backup"), shoot.files("destination"));
    assert_eq!(
        names(&shoot.files("destination")),
        ["DSC_0001.JPG", "DSC_0001.NEF", "DSC_0002.MOV"]
    );
}

#[test]
fn a_destination_that_was_deleted_is_copied_again() {
    let shoot = Shoot::with_card(PAIR_AND_CLIP);
    shoot.ingest(shoot.plan());
    let first_copy = shoot.files("destination");
    fs::remove_dir_all(shoot.path("destination")).unwrap();

    shoot.ingest(shoot.plan());

    assert_eq!(shoot.files("destination"), first_copy);
}

#[test]
fn a_backup_missing_one_file_of_a_pair_gets_it_back() {
    let shoot = Shoot::with_card(PAIR_AND_CLIP);
    shoot.ingest(shoot.plan_with_backup());
    fs::remove_file(shoot.path("backup/DSC_0001.JPG")).unwrap();

    shoot.ingest(shoot.plan_with_backup());

    assert_eq!(shoot.files("backup"), shoot.files("destination"));
    assert_eq!(shoot.files("destination").len(), 3);
}

#[test]
fn an_edited_jpeg_is_neither_copied_again_nor_overwritten() {
    let shoot = Shoot::with_card(PAIR_AND_CLIP);
    shoot.ingest(shoot.plan());
    shoot.write("destination/DSC_0001.JPG", "cropped and captioned");

    let again = shoot.ingest(shoot.plan());
    let adding_a_backup = shoot.ingest(shoot.plan_with_backup());

    assert_eq!(again.counts(), counted(0, 3, 0));
    assert_eq!(adding_a_backup.counts(), counted(3, 0, 0));
    assert_eq!(shoot.files("backup")["DSC_0001.JPG"], "jpeg one");
    let destination = shoot.files("destination");
    assert_eq!(destination["DSC_0001.JPG"], "cropped and captioned");
    assert_eq!(destination.len(), 3);
}

#[test]
fn a_card_shot_further_after_culling_brings_the_culled_photo_back_only_when_asked() {
    let shoot = Shoot::with_card(PAIR_AND_CLIP);
    shoot.ingest(shoot.plan());
    shoot.delete("destination/DSC_0002.MOV");
    shoot.shoot_another("DSC_0003.NEF", "raw three");

    let leaving = shoot.ingest(leaving_missing_files(shoot.plan_with_backup()));
    let bringing_back = shoot.ingest(shoot.plan_with_backup());

    assert_eq!(leaving.counts(), counted(4, 0, 1));
    assert_eq!(bringing_back.counts(), counted(1, 3, 0));
    assert_eq!(shoot.files("destination"), shoot.files("backup"));
}

#[test]
fn a_voice_memo_and_a_card_sidecar_gone_from_the_destination_are_copied_again() {
    let shoot = Shoot::with_card(&[
        ("DSC_0001.NEF", "raw one"),
        ("DSC_0001.WAV", "spoken caption"),
        ("DSC_0001.XMP", "rated in camera"),
    ]);
    shoot.ingest(shoot.plan());
    let first_copy = shoot.files("destination");
    shoot.delete("destination/DSC_0001.WAV");
    shoot.delete("destination/DSC_0001.XMP");

    let again = shoot.ingest(shoot.plan());

    assert_eq!(again.counts(), counted(2, 1, 0));
    assert_eq!(shoot.files("destination"), first_copy);
}

#[test]
fn an_edited_sidecar_survives_the_return_of_its_photo() {
    let shoot = Shoot::with_card(&[("DSC_0001.NEF", "raw one")]);
    let with_sidecar = |plan: IngestPlan| IngestPlan {
        metadata: Some(writing_a_sidecar()),
        ..plan
    };
    shoot.ingest(with_sidecar(shoot.plan()));
    shoot.write("destination/DSC_0001.xmp", "developed by hand");
    shoot.delete("destination/DSC_0001.NEF");

    shoot.ingest(with_sidecar(shoot.plan_with_backup()));

    let destination = shoot.files("destination");
    assert_eq!(names(&destination), ["DSC_0001.NEF", "DSC_0001.xmp"]);
    assert_eq!(destination["DSC_0001.xmp"], "developed by hand");
    assert_eq!(shoot.files("backup")["DSC_0001.xmp"], "from the template");
}

#[test]
fn a_deleted_file_returns_where_the_backup_has_it_after_the_folder_setting_changed() {
    let shoot = Shoot::with_card(&[("DSC_0001.NEF", "raw one")]);
    shoot.ingest(shoot.plan_with_backup());
    shoot.delete("destination/DSC_0001.NEF");
    let into_another_folder = || IngestPlan {
        layout: Layout::keeping_camera_names("later").unwrap(),
        ..shoot.plan_with_backup()
    };

    shoot.ingest(into_another_folder());
    let again = shoot.ingest(into_another_folder());

    assert_eq!(again.counts(), counted(0, 1, 0));
    assert_eq!(names(&shoot.files("destination")), ["DSC_0001.NEF"]);
}

#[test]
fn a_different_file_under_the_name_in_the_backup_is_left_alone() {
    let shoot = Shoot::with_card(&[("DSC_0001.NEF", "raw one")]);
    shoot.ingest(shoot.plan());
    shoot.write("backup/DSC_0001.NEF", "another camera");

    let filling = shoot.ingest(shoot.plan_with_backup());
    let again = shoot.ingest(shoot.plan_with_backup());

    assert_eq!(filling.counts(), counted(1, 0, 0));
    assert_eq!(again.counts(), counted(0, 1, 0));
    let backup = shoot.files("backup");
    assert_eq!(backup["DSC_0001.NEF"], "another camera");
    assert_eq!(backup["DSC_0001_1.NEF"], "raw one");
    assert_eq!(names(&shoot.files("destination")), ["DSC_0001.NEF"]);
}

#[test]
fn a_culled_photo_whose_name_went_to_another_card_returns_under_a_new_one() {
    let shoot = Shoot::with_card(&[("DSC_0001.NEF", "first card")]);
    shoot.ingest(shoot.plan());
    shoot.delete("destination/DSC_0001.NEF");
    shoot.write("other card/DCIM/100NCZ_6/DSC_0001.NEF", "other card");
    shoot.ingest_card("other card", shoot.plan());

    let leaving = shoot.ingest(leaving_missing_files(shoot.plan()));
    let bringing_back = shoot.ingest(shoot.plan());
    let again = shoot.ingest(shoot.plan());

    assert_eq!(leaving.counts(), counted(0, 0, 1));
    assert_eq!(bringing_back.counts(), counted(1, 0, 0));
    assert_eq!(again.counts(), counted(0, 1, 0));
    let destination = shoot.files("destination");
    assert_eq!(destination["DSC_0001.NEF"], "other card");
    assert_eq!(destination["DSC_0001_1.NEF"], "first card");
}

#[test]
fn a_ledger_from_before_this_check_still_knows_what_is_there() {
    let shoot = Shoot::with_card(PAIR_AND_CLIP);
    shoot.ingest(shoot.plan_with_backup());
    make_the_ledger_an_old_one(&shoot);
    shoot.write("destination/DSC_0001.JPG", "cropped and captioned");
    shoot.delete("backup/DSC_0002.MOV");

    let surveyed = shoot.survey(&shoot.plan_with_backup());
    let again = shoot.ingest(shoot.plan_with_backup());

    assert_eq!(surveyed.count.kept, 1);
    assert_eq!(again.counts(), counted(1, 2, 0));
    assert_eq!(shoot.files("backup").len(), 3);
    assert_eq!(shoot.files("destination").len(), 3);
}

fn make_the_ledger_an_old_one(shoot: &Shoot) {
    rusqlite::Connection::open(shoot.path("ledger.sqlite"))
        .unwrap()
        .execute_batch(
            "ALTER TABLE files DROP COLUMN backup_size;
             ALTER TABLE files DROP COLUMN displaced;",
        )
        .unwrap();
}

#[test]
fn an_old_ledger_finds_the_backup_of_a_jpeg_the_template_rewrote_and_someone_edited() {
    let shoot = Shoot::with_card(&[("DSC_0001.JPG", "jpeg one")]);
    let plan = || IngestPlan {
        metadata: Some(Box::new(|_| {
            Ok(MetadataOutput::RewrittenFile(
                b"jpeg one, captioned".to_vec(),
            ))
        })),
        ..shoot.plan_with_backup()
    };
    shoot.ingest(plan());
    make_the_ledger_an_old_one(&shoot);
    shoot.write("destination/DSC_0001.JPG", "edited");

    let again = shoot.ingest(plan());

    assert_eq!(again.counts(), counted(0, 1, 0));
    assert_eq!(names(&shoot.files("backup")), ["DSC_0001.JPG"]);
}

#[test]
fn a_skipped_template_is_counted_and_reported() {
    let shoot = Shoot::with_card(&[("DSC_0001.JPG", "jpeg one")]);
    let plan = IngestPlan {
        metadata: Some(Box::new(|_| {
            Ok(MetadataOutput::Skipped("not a JPEG".to_owned()))
        })),
        ..shoot.plan()
    };

    let run = shoot.ingest(plan);

    assert_eq!(
        run.counts(),
        FileCounts {
            without_metadata: 1,
            ..counted(1, 0, 0)
        }
    );
    assert!(run.events.iter().any(|event| matches!(
        event,
        IngestEvent::MetadataSkipped { name, reason, .. }
            if name == "DSC_0001.JPG" && reason == "not a JPEG"
    )));
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_fails_its_files_and_is_never_called_missing() {
    use std::os::unix::fs::PermissionsExt;

    for locked_folder in ["destination", "backup"] {
        let shoot = Shoot::with_card(PAIR_AND_CLIP);
        shoot.ingest(shoot.plan_with_backup());
        let folder = shoot.path(locked_folder);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&folder).is_ok() {
            return;
        }
        let plan = leaving_missing_files(shoot.plan_with_backup());

        let card = Card::open(&shoot.path("card")).unwrap();
        let survey = survey_card(&card, Some(&history_of(&plan)), &plan.filters).unwrap();
        let run = shoot.ingest(plan);

        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(survey.selection(&IngestFilters::default()).count.kept, 0);
        let survey_failure = survey.check_failure(&IngestFilters::default()).unwrap();
        assert!(survey_failure.contains(locked_folder), "{survey_failure}");
        assert_eq!(
            run.counts(),
            FileCounts {
                failed: 3,
                ..FileCounts::default()
            }
        );
        assert!(run.failures()[0].starts_with("cannot check "));
    }
}

#[test]
fn the_survey_counts_what_the_run_copies() {
    let changed_after_the_first_ingest = || {
        let shoot = Shoot::with_card(PAIR_AND_CLIP);
        shoot.ingest(shoot.plan_with_backup());
        shoot.delete("destination/DSC_0001.NEF");
        shoot.delete("backup/DSC_0002.MOV");
        shoot.write("destination/DSC_0001.JPG", "cropped and captioned");
        shoot.shoot_another("DSC_0003.NEF", "raw three");
        shoot
    };
    for skip_ingested in [true, false] {
        for copy_missing in [true, false] {
            for with_backup in [true, false] {
                let shoot = changed_after_the_first_ingest();
                let plan = || IngestPlan {
                    filters: IngestFilters {
                        skip_ingested,
                        copy_missing,
                        ..IngestFilters::default()
                    },
                    ..match with_backup {
                        true => shoot.plan_with_backup(),
                        false => shoot.plan(),
                    }
                };

                let surveyed = shoot.survey(&plan());
                let run = shoot.ingest(plan());

                let case = (skip_ingested, copy_missing, with_backup);
                assert_eq!(surveyed.count.kept, run.counts().copied, "{case:?}");
                assert_eq!(surveyed.bytes, run.summary.bytes_copied, "{case:?}");
            }
        }
    }
}

#[test]
fn another_cards_sidecar_under_a_reused_name_does_not_pass_for_this_cards_own() {
    for card_sidecar_is_merged in [false, true] {
        let shoot = Shoot::with_card(&[
            ("DSC_0001.NEF", "first card"),
            ("DSC_0001.XMP", "rated in the first camera"),
        ]);
        for on_card in ["DSC_0001.NEF", "DSC_0001.XMP"] {
            shoot.shot_an_hour_ago(&format!("card/DCIM/100NCZ_6/{on_card}"));
        }
        let plan = || IngestPlan {
            metadata: card_sidecar_is_merged.then(writing_a_sidecar),
            ..shoot.plan()
        };
        shoot.ingest(plan());
        for culled in shoot.files("destination").keys() {
            shoot.delete(&format!("destination/{culled}"));
        }
        shoot.write("other card/DCIM/100NCZ_6/DSC_0001.NEF", "other card");
        let with_a_template_sidecar = IngestPlan {
            metadata: Some(writing_a_sidecar()),
            ..shoot.plan()
        };
        shoot.ingest_card("other card", with_a_template_sidecar);

        let bringing_back = shoot.ingest(plan());

        assert_eq!(
            bringing_back.counts(),
            counted(2, 0, 0),
            "merged: {card_sidecar_is_merged} {:?}",
            shoot.files("destination")
        );
        assert_eq!(
            shoot.files("destination").len(),
            4,
            "merged: {card_sidecar_is_merged}"
        );
    }
}
