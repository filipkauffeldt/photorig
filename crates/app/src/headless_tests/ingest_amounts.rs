use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::*;
use crate::state::{IngestPath, Overlay};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

fn card_of(root: &Path, card: &str, files: &[(&str, u64)]) -> PathBuf {
    let card = root.join(card);
    let folder = card.join("DCIM/100NCZ_6");
    std::fs::create_dir_all(&folder).unwrap();
    for &(name, size) in files {
        std::fs::File::create(folder.join(name))
            .unwrap()
            .set_len(size)
            .unwrap();
    }
    card
}

fn sheet_with_cards(destination: &Path, cards: &[&Path]) -> Harness {
    sheet_with_cards_in(synthetic(5), destination, cards)
}

fn app_whose_disks_have_free(readings: [(PathBuf, u64); 2]) -> Harness {
    let mut app = synthetic(5);
    let readings = HashMap::from(readings);
    app.runtime.update(|state, _| {
        state.ingest.free_space_reading_for_tests =
            Some(Arc::new(move |folder| readings.get(folder).copied()));
    });
    app
}

fn sheet_with_cards_in(mut app: Harness, destination: &Path, cards: &[&Path]) -> Harness {
    let destination = destination.to_owned();
    app.runtime.update(|state, _| {
        state.settings.ingest.destination = Some(destination);
    });
    app.command_key('g');
    app.runtime.update(|state, _| {
        for card in cards {
            state.add_card_folder(card);
        }
    });
    wait_for_every_survey(&mut app);
    app
}

fn wait_for_every_survey(app: &mut Harness) {
    app.wait_until("the card surveys", |state| {
        let cards = state.ingest.available.all();
        !cards.is_empty() && cards.iter().all(|known| known.survey.is_some())
    });
    app.settle();
}

fn text_of(app: &Harness, key: &str) -> String {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
        .unwrap_or_else(|| panic!("no text at {key:?}"))
}

fn amount_at(app: &Harness, key: &str) -> (String, String) {
    (
        text_of(app, &format!("{key}-files")),
        text_of(app, &format!("{key}-size")),
    )
}

fn amount(files: &str, size: &str) -> (String, String) {
    (files.to_owned(), size.to_owned())
}

#[test]
fn each_source_and_the_total_show_the_files_and_bytes_the_file_types_would_copy() {
    let root = tempfile::tempdir().unwrap();
    let camera = card_of(
        root.path(),
        "A",
        &[
            ("a1.NEF", 5 * MIB),
            ("a2.NEF", 5 * MIB),
            ("a3.JPG", 3 * MIB / 2),
        ],
    );
    let second = card_of(root.path(), "B", &[("b1.NEF", 2 * MIB)]);
    let mut app = sheet_with_cards(&root.path().join("match day"), &[&camera, &second]);

    assert_eq!(amount_at(&app, "card0"), amount("3 files", "11.5 MB"));
    assert_eq!(amount_at(&app, "card1"), amount("1 file", "2.0 MB"));
    assert_eq!(amount_at(&app, "total"), amount("4 files", "13.5 MB"));

    app.click_text("RAW");

    assert_eq!(amount_at(&app, "card0"), amount("2 of 3", "10.0 MB"));
    assert_eq!(amount_at(&app, "total"), amount("3 files", "12.0 MB"));

    app.click("card-check1");

    assert_eq!(amount_at(&app, "total"), amount("2 files", "10.0 MB"));
}

#[test]
fn files_already_ingested_count_again_once_skip_ingested_is_off_without_rereading_the_card() {
    let root = tempfile::tempdir().unwrap();
    let card = card_of(root.path(), "A", &[("a1.NEF", MIB), ("a2.NEF", MIB)]);
    let mut app = sheet_with_cards(&root.path().join("match day"), &[&card]);
    app.click("start-ingest");
    app.wait_until("the card to finish", |state| {
        !state.ingest.runs.is_empty() && state.ingest.is_idle()
    });

    app.command_key('g');
    app.wait_until("the card surveyed against the ledger", |state| {
        state
            .ingest
            .amount_to_copy(&state.settings)
            .is_some_and(|amount| amount.files == 0)
    });
    app.settle();
    assert_eq!(amount_at(&app, "card0"), amount("0 of 2", "0 KB"));

    std::fs::remove_dir_all(&card).unwrap();
    app.click("skip-ingested");

    assert_eq!(amount_at(&app, "card0"), amount("2 files", "2.0 MB"));
    assert_eq!(amount_at(&app, "total"), amount("2 files", "2.0 MB"));
}

#[test]
fn a_total_larger_than_the_free_space_is_warned_about_and_can_still_be_ingested() {
    let root = tempfile::tempdir().unwrap();
    let card = card_of(root.path(), "A", &[("a1.NEF", 2 * MIB)]);
    let destination = root.path().join("match day");
    let backup = root.path().join("backup");
    let disks =
        app_whose_disks_have_free([(destination.clone(), MIB), (backup.clone(), 200 * MIB)]);
    let mut app = sheet_with_cards_in(disks, &destination, &[&card]);
    app.runtime.update(|state, _| {
        state.set_ingest_path(crate::state::IngestPath::Backup, Some(backup.clone()));
    });
    app.wait_until("the free space of both folders", |state| {
        state.ingest.free_space.len() == 2
    });
    app.settle();

    assert_eq!(
        text_of(&app, "destination-space"),
        "1.0 MB free · not enough"
    );
    assert_eq!(text_of(&app, "backup-space"), "200 MB free");
    assert!(app.state().ingest.can_start(&app.state().settings));
    app.click("start-ingest");
    assert!(matches!(app.state().overlay.top, Overlay::None));
    app.wait_until("the card to finish", |state| state.ingest.is_idle());
}

#[test]
fn a_card_says_how_many_photos_and_videos_stay_in_folders_that_are_not_read() {
    let root = tempfile::tempdir().unwrap();
    let stray = card_of(root.path(), "A", &[("a1.NEF", MIB)]);
    std::fs::create_dir(stray.join("EXPORT")).unwrap();
    for name in ["holiday.jpg", "EXPORT/a.tif", "EXPORT/b.mov"] {
        std::fs::write(stray.join(name), b"x").unwrap();
    }
    let clean = card_of(root.path(), "B", &[("b1.NEF", MIB)]);
    let mut app = sheet_with_cards(&root.path().join("match day"), &[&stray, &clean]);
    app.wait_until("what stays on the cards", |state| {
        let cards = state.ingest.available.all();
        cards.iter().all(|known| known.left_on_card.is_some())
    });
    app.settle();

    assert_eq!(
        text_of(&app, "left-on-card0"),
        "3 photos or videos in other folders stay on the card"
    );
    assert!(!app.shows("left-on-card1"));

    let (x, y) = app.position("left-on-card0");
    app.runtime.pointer_move(x, y);
    for _ in 0..180 {
        app.runtime.frame(1.0 / 60.0);
    }
    assert_eq!(
        app.runtime.help_tooltip().map(|(text, _)| text),
        Some("top level, EXPORT")
    );
}

#[test]
fn what_stays_on_a_card_is_counted_once_however_often_the_card_is_surveyed_again() {
    let root = tempfile::tempdir().unwrap();
    let card = card_of(root.path(), "A", &[("a1.NEF", MIB)]);
    std::fs::write(card.join("holiday.jpg"), b"x").unwrap();
    let mut app = sheet_with_cards(&root.path().join("match day"), &[&card]);
    app.wait_until("what stays on the card", |state| {
        state.ingest.available.all()[0].left_on_card.is_some()
    });
    std::fs::remove_file(card.join("holiday.jpg")).unwrap();
    std::fs::write(card.join("DCIM/100NCZ_6/a2.NEF"), b"x").unwrap();

    let other_destination = root.path().join("cup final");
    app.runtime.update(|state, _| {
        state.set_ingest_path(IngestPath::Destination, Some(other_destination));
    });
    app.wait_until("the card surveyed again", |state| {
        let filters = state.settings.ingest.ingest_filters();
        state.ingest.available.all()[0]
            .selection(&filters)
            .is_some_and(|selection| selection.count.total == 2)
    });
    app.settle();

    assert_eq!(
        text_of(&app, "left-on-card0"),
        "1 photo or video in another folder stays on the card"
    );
}
