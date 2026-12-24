use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::thread;

use photorig_ingest::{
    Card, CardSummary, IngestHistory, IngestPlan, IngestSession, Layout, survey_card,
};

const CLIP: &str = "PRIVATE/M4ROOT/CLIP/C0001.MP4";
const PICTURE: &str = "PRIVATE/M4ROOT/THMBNL/C0001T01.JPG";

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, content) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

fn plan(root: &Path) -> IngestPlan {
    IngestPlan {
        layout: Layout::keeping_camera_names("").unwrap(),
        backup: Some(root.join("backup")),
        ..IngestPlan::new(root.join("destination"), root.join("ledger.sqlite"))
    }
}

fn ingest(plan: IngestPlan, card: &Path) -> CardSummary {
    let (sender, events) = mpsc::sync_channel(64);
    let draining = thread::spawn(move || events.into_iter().count());
    let mut session = IngestSession::start(plan, sender).unwrap();
    assert!(
        session
            .add_cards(vec![Card::open(card).unwrap()])
            .is_empty()
    );
    let summary = session.finish().remove(0);
    draining.join().unwrap();
    summary
}

fn files(folder: &Path) -> BTreeMap<String, String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let content = fs::read_to_string(entry.path()).unwrap();
            (entry.file_name().to_string_lossy().into_owned(), content)
        })
        .collect()
}

fn named(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(name, content)| (name.to_string(), content.to_string()))
        .collect()
}

#[test]
fn a_clip_takes_its_picture_along_and_only_the_clip_is_counted() {
    type Files = &'static [(&'static str, &'static str)];
    let cards: [(Files, Files); 5] = [
        (
            &[(CLIP, "clip"), (PICTURE, "picture")],
            &[("C0001.MP4", "clip"), ("C0001.THM", "picture")],
        ),
        (
            &[
                ("DCIM/100/MVI_1.AVI", "clip"),
                ("DCIM/100/MVI_1.THM", "picture"),
            ],
            &[("MVI_1.AVI", "clip"), ("MVI_1.THM", "picture")],
        ),
        (
            &[
                ("DCIM/100/CRW_1.CRW", "raw"),
                ("DCIM/100/CRW_1.THM", "stamp"),
            ],
            &[("CRW_1.CRW", "raw"), ("CRW_1.THM", "stamp")],
        ),
        (&[(CLIP, "clip"), (PICTURE, "")], &[("C0001.MP4", "clip")]),
        (&[(CLIP, "clip")], &[("C0001.MP4", "clip")]),
    ];
    for (on_card, copied) in cards {
        let root = tempfile::tempdir().unwrap();
        let card = root.path().join("card");
        write(&card, on_card);
        let plan = plan(root.path());
        let history = IngestHistory {
            ledger_path: plan.ledger_path.clone(),
            destination: plan.destination.clone(),
            backup: plan.backup.clone(),
        };
        let selection = survey_card(&Card::open(&card).unwrap(), Some(&history), &plan.filters)
            .unwrap()
            .selection(&plan.filters);

        let summary = ingest(plan, &card);

        assert_eq!(files(&root.path().join("destination")), named(copied));
        assert_eq!(files(&root.path().join("backup")), named(copied));
        let is_clip = on_card[0].0 != "DCIM/100/CRW_1.CRW";
        let counted = if is_clip { 1 } else { 2 };
        assert_eq!(summary.counts.copied, counted, "{on_card:?}");
        assert_eq!(summary.counts.failed, 0);
        assert_eq!(selection.count.kept, counted);
        let room_for_a_picture = if is_clip { 1 << 20 } else { 0 };
        assert_eq!(
            selection.destination_bytes,
            selection.bytes + room_for_a_picture
        );
    }
}

#[test]
fn a_clip_never_takes_a_name_that_holds_another_clips_picture() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    write(&first, &[(CLIP, "one"), (PICTURE, "of one")]);
    let second = root.path().join("second");
    write(
        &second,
        &[
            ("DCIM/100/C0001.MOV", "two"),
            ("DCIM/100/C0001.THM", "of two"),
        ],
    );

    let third = root.path().join("third");
    write(&third, &[(CLIP, "three"), (PICTURE, "of three")]);

    ingest(plan(root.path()), &first);
    ingest(plan(root.path()), &second);
    ingest(plan(root.path()), &third);
    let again = ingest(plan(root.path()), &first);

    assert_eq!(again.counts.copied, 0);
    let copied = [
        ("C0001.MP4", "one"),
        ("C0001.THM", "of one"),
        ("C0001_1.MOV", "two"),
        ("C0001_1.THM", "of two"),
        ("C0001_2.MP4", "three"),
        ("C0001_2.THM", "of three"),
    ];
    assert_eq!(files(&root.path().join("destination")), named(&copied));
    assert_eq!(files(&root.path().join("backup")), named(&copied));
}

#[test]
fn a_card_whose_thm_was_copied_as_a_file_of_its_own_copies_nothing_again() {
    let root = tempfile::tempdir().unwrap();
    let card = root.path().join("card");
    write(&card, &[("DCIM/100/MVI_1.THM", "picture")]);
    ingest(plan(root.path()), &card);
    write(&card, &[("DCIM/100/MVI_1.AVI", "clip")]);
    ingest(plan(root.path()), &card);

    let again = ingest(plan(root.path()), &card);

    assert_eq!(again.counts.copied, 0);
    assert_eq!(again.counts.failed, 0);
    assert_eq!(again.counts.already_there, 1);
    assert_eq!(
        files(&root.path().join("destination")),
        named(&[("MVI_1.AVI", "clip"), ("MVI_1.THM", "picture")])
    );
}

#[test]
fn ingesting_a_card_again_adds_the_pictures_its_copied_clips_lack() {
    let root = tempfile::tempdir().unwrap();
    let card = root.path().join("card");
    write(&card, &[(CLIP, "clip")]);
    ingest(plan(root.path()), &card);
    write(&card, &[(PICTURE, "picture")]);

    let again = ingest(plan(root.path()), &card);

    assert_eq!(again.counts.copied, 0);
    let copied = named(&[("C0001.MP4", "clip"), ("C0001.THM", "picture")]);
    assert_eq!(files(&root.path().join("destination")), copied);
    assert_eq!(files(&root.path().join("backup")), copied);
}

#[cfg(unix)]
#[test]
fn a_picture_that_cannot_be_inspected_takes_the_name_but_never_fails_the_clip() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let card = root.path().join("card");
    write(&card, &[(CLIP, "clip"), (PICTURE, "picture")]);
    let standing = root.path().join("destination/C0001.THM");
    write(root.path(), &[("destination/C0001.THM", "picture")]);
    fs::set_permissions(&standing, fs::Permissions::from_mode(0o000)).unwrap();

    let summary = ingest(plan(root.path()), &card);

    assert_eq!(summary.counts.failed, 0);
    assert_eq!(summary.counts.copied, 1);
    assert!(root.path().join("destination/C0001_1.MP4").is_file());
}
