use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cull_core::{CardId, IngestEvent};
use cull_ingest::{
    Card, CardOutcome, CardSummary, IngestError, IngestPlan, IngestSession, Layout,
    MAX_CONCURRENT_CARDS, MetadataOutput, ReadLimit,
};
use tempfile::TempDir;

const KILLED_CHILD_ROOT: &str = "CULL_INGEST_KILL_TEST_ROOT";

struct Run {
    events: Vec<IngestEvent>,
    summaries: Vec<CardSummary>,
}

impl Run {
    fn copied_source_paths(&self, card: CardId) -> Vec<PathBuf> {
        self.events
            .iter()
            .filter_map(|event| match event {
                IngestEvent::FileCopied {
                    card: from, record, ..
                } if *from == card => Some(record.source.clone().unwrap().original_path),
                _ => None,
            })
            .collect()
    }

    fn totals(&self) -> (u32, u32, u32) {
        self.summaries.iter().fold((0, 0, 0), |totals, summary| {
            (
                totals.0 + summary.files_copied,
                totals.1 + summary.files_skipped,
                totals.2 + summary.files_failed,
            )
        })
    }
}

fn ingest(plan: IngestPlan, cards: Vec<Card>) -> Run {
    let (sender, receiver) = mpsc::sync_channel(16);
    let collector = thread::spawn(move || receiver.into_iter().collect::<Vec<_>>());
    let mut session = IngestSession::start(plan, sender).unwrap();
    assert!(session.add_cards(cards).is_empty());
    let summaries = session.finish();
    Run {
        events: collector.join().unwrap(),
        summaries,
    }
}

fn plan_in(root: &Path) -> IngestPlan {
    IngestPlan {
        backup: Some(root.join("backup")),
        layout: Layout::new("", "{filename}").unwrap(),
        verify: true,
        ..IngestPlan::new(root.join("destination"), root.join("ledger.sqlite"))
    }
}

fn content_of(card_name: &str, number: u32, length: usize) -> Vec<u8> {
    format!("{card_name}/{number};")
        .bytes()
        .cycle()
        .take(length)
        .collect()
}

fn write_file(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn make_card(root: &Path, name: &str, prefix: &str, file_count: u32, length: usize) -> PathBuf {
    let card = root.join(name);
    for number in 1..=file_count {
        write_file(
            &card.join(format!("DCIM/100NCZ_6/{prefix}{number:04}.NEF")),
            &content_of(name, number, length),
        );
    }
    card
}

fn open(card: &Path) -> Card {
    Card::open(card).unwrap()
}

fn files_below(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
                continue;
            }
            let relative = entry.path().strip_prefix(folder).unwrap().to_owned();
            found.insert(
                relative.to_string_lossy().into_owned(),
                fs::read(entry.path()).unwrap(),
            );
        }
    }
    found
}

fn count_published_files(folder: &Path) -> usize {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "NEF")
        })
        .count()
}

fn sorted_contents(files: &BTreeMap<String, Vec<u8>>) -> Vec<Vec<u8>> {
    let mut contents: Vec<_> = files.values().cloned().collect();
    contents.sort();
    contents
}

fn three_cards(root: &Path) -> Vec<PathBuf> {
    ["A", "B", "C"]
        .iter()
        .map(|name| make_card(root, name, &format!("{name}_"), 20, 200_000))
        .collect()
}

#[test]
fn three_throttled_cards_ingest_concurrently_with_events_in_filename_order() {
    let root = TempDir::new().unwrap();
    let card_roots = three_cards(root.path());
    let limit = ReadLimit::megabytes_per_second(10).unwrap();
    let cards: Vec<Card> = card_roots
        .iter()
        .map(|card| open(card).with_read_limit(limit))
        .collect();
    let started = Instant::now();

    let run = ingest(plan_in(root.path()), cards.clone());

    let elapsed = started.elapsed();
    assert_eq!(run.totals(), (60, 0, 0));
    let seconds_per_card = 20.0 * 200_000.0 / 10e6;
    assert!(elapsed >= Duration::from_secs_f64(seconds_per_card));
    for card in &cards {
        let copied = run.copied_source_paths(card.id());
        let mut in_filename_order = copied.clone();
        in_filename_order.sort();
        assert_eq!(copied.len(), 20);
        assert_eq!(copied, in_filename_order);
    }
    let first_finished = run
        .events
        .iter()
        .position(|event| matches!(event, IngestEvent::CardFinished { .. }))
        .unwrap();
    let cards_copying_before_any_finished: BTreeSet<CardId> = run.events[..first_finished]
        .iter()
        .filter_map(|event| match event {
            IngestEvent::FileCopied { card, .. } => Some(*card),
            _ => None,
        })
        .collect();
    assert_eq!(cards_copying_before_any_finished.len(), 3);
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(destination.len(), 60);
    assert_eq!(destination, files_below(&root.path().join("backup")));
    assert_eq!(destination["B_0007.NEF"], content_of("B", 7, 200_000));
}

#[test]
fn a_second_run_skips_everything_and_a_new_file_is_still_copied() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 5, 1000);
    ingest(plan_in(root.path()), vec![open(&card)]);

    let again = ingest(plan_in(root.path()), vec![open(&card)]);
    assert_eq!(again.totals(), (0, 5, 0));

    write_file(&card.join("DCIM/100NCZ_6/_DSC0006.NEF"), b"newer");
    let with_new_file = ingest(plan_in(root.path()), vec![open(&card)]);
    assert_eq!(with_new_file.totals(), (1, 5, 0));
}

#[test]
fn killing_the_process_mid_run_and_running_again_completes_without_duplicates() {
    if let Some(root) = std::env::var_os(KILLED_CHILD_ROOT) {
        let root = PathBuf::from(root);
        let limit = ReadLimit::megabytes_per_second(4).unwrap();
        let cards = ["A", "B", "C"].map(|name| open(&root.join(name)).with_read_limit(limit));
        ingest(numbered_plan_in(&root), cards.to_vec());
        return;
    }
    let root = TempDir::new().unwrap();
    let card_roots = three_cards(root.path());
    let destination = root.path().join("destination");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "killing_the_process_mid_run_and_running_again_completes_without_duplicates",
        ])
        .env(KILLED_CHILD_ROOT, root.path())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while count_published_files(&destination) < 12 {
        assert!(Instant::now() < deadline, "the child never copied anything");
        thread::sleep(Duration::from_millis(5));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let copied_before_the_kill = count_published_files(&destination);
    assert!(copied_before_the_kill < 60);

    let cards = card_roots.iter().map(|card| open(card)).collect();
    let resumed = ingest(numbered_plan_in(root.path()), cards);

    let (copied, skipped, failed) = resumed.totals();
    assert_eq!((copied + skipped, failed), (60, 0));
    assert!(skipped > 0);
    let written = files_below(&destination);
    let originals: BTreeMap<String, Vec<u8>> = card_roots
        .iter()
        .flat_map(|card| files_below(card))
        .enumerate()
        .map(|(index, (_, content))| (index.to_string(), content))
        .collect();
    assert_eq!(sorted_contents(&written), sorted_contents(&originals));
    assert!(written.keys().all(|name| name.ends_with(".NEF")));
    assert_eq!(written, files_below(&root.path().join("backup")));
    let sequence_numbers: BTreeSet<&str> = written.keys().map(|name| &name[..4]).collect();
    assert_eq!(sequence_numbers.len(), 60);
}

fn numbered_plan_in(root: &Path) -> IngestPlan {
    IngestPlan {
        layout: Layout::new("", "{seq}_{filename}").unwrap(),
        ..plan_in(root)
    }
}

#[test]
fn files_published_but_never_recorded_are_adopted_instead_of_duplicated() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 3, 1000);
    ingest(plan_in(root.path()), vec![open(&card)]);
    fs::remove_file(root.path().join("ledger.sqlite")).unwrap();
    fs::remove_file(root.path().join("backup/_DSC0002.NEF")).unwrap();
    write_file(&root.path().join("backup/_DSC0002.NEF.part"), b"half");

    let again = ingest(plan_in(root.path()), vec![open(&card)]);

    assert_eq!(again.totals(), (3, 0, 0));
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(destination.len(), 3);
    assert_eq!(destination, files_below(&root.path().join("backup")));
}

#[test]
fn equal_names_from_different_cards_never_overwrite_each_other() {
    let root = TempDir::new().unwrap();
    let first = make_card(root.path(), "A", "DSC_", 10, 1000);
    let second = make_card(root.path(), "B", "DSC_", 10, 1000);
    let identical_to_first = make_card(root.path(), "C", "DSC_", 0, 0);
    for (name, content) in files_below(&first) {
        write_file(&identical_to_first.join(name), &content);
    }

    let run = ingest(
        plan_in(root.path()),
        vec![open(&first), open(&second), open(&identical_to_first)],
    );

    assert_eq!(run.totals(), (30, 0, 0));
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(destination.len(), 30);
    assert!(destination.contains_key("DSC_0001.NEF"));
    assert!(destination.contains_key("DSC_0001_2.NEF"));
}

#[test]
fn sequence_numbers_continue_across_cards_in_the_order_they_were_added() {
    let root = TempDir::new().unwrap();
    let first = make_card(root.path(), "A", "_DSC", 3, 100);
    let second = make_card(root.path(), "B", "_DSC", 3, 100);

    ingest(
        numbered_plan_in(root.path()),
        vec![open(&first), open(&second)],
    );

    let names: Vec<String> = files_below(&root.path().join("destination"))
        .into_keys()
        .collect();
    assert_eq!(
        names,
        [
            "0001__DSC0001.NEF",
            "0002__DSC0002.NEF",
            "0003__DSC0003.NEF",
            "0004__DSC0001.NEF",
            "0005__DSC0002.NEF",
            "0006__DSC0003.NEF",
        ]
    );
}

#[test]
fn a_raw_and_jpeg_pair_is_one_record_with_a_shared_name_and_a_sidecar() {
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    write_file(&card.join("DCIM/100NIKON/DSC_0001.NEF"), b"raw");
    write_file(&card.join("DCIM/100NIKON/DSC_0001.JPG"), b"jpeg");
    write_file(&card.join("DCIM/100NIKON/DSC_0002.MOV"), b"movie");
    let plan = IngestPlan {
        layout: Layout::new("{card}", "{seq:3}").unwrap(),
        metadata: Some(Box::new(|file| {
            Ok(match file.destination.extension() {
                Some(extension) if extension == "NEF" => MetadataOutput::Sidecar(b"<xmp/>".into()),
                _ => MetadataOutput::RewrittenFile([file.bytes, b"+iptc"].concat()),
            })
        })),
        ..plan_in(root.path())
    };

    let run = ingest(plan, vec![open(&card)]);

    let records: Vec<_> = run
        .events
        .iter()
        .filter_map(|event| match event {
            IngestEvent::FileCopied { record, .. } => Some(record),
            _ => None,
        })
        .collect();
    assert_eq!(records.len(), 1);
    assert!(records[0].path.ends_with("destination/card/001.NEF"));
    assert!(
        records[0]
            .companion
            .as_ref()
            .unwrap()
            .ends_with("destination/card/001.JPG")
    );
    assert_eq!(run.totals(), (1, 1, 0));
    let destination = files_below(&root.path().join("destination/card"));
    assert_eq!(destination["001.NEF"], b"raw");
    assert_eq!(destination["001.JPG"], b"jpeg+iptc");
    assert_eq!(destination["001.xmp"], b"<xmp/>");
}

#[test]
fn cancelling_stops_early_and_the_next_run_copies_the_rest() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 20, 100_000);
    let limit = ReadLimit::megabytes_per_second(2).unwrap();
    let (sender, receiver) = mpsc::sync_channel(64);
    let mut session = IngestSession::start(plan_in(root.path()), sender).unwrap();
    session.add_cards(vec![open(&card).with_read_limit(limit)]);
    receiver
        .iter()
        .find(|event| matches!(event, IngestEvent::FileCopied { .. }))
        .unwrap();

    session.cancel();
    let cancelled = session.finish().remove(0);
    let rest = ingest(plan_in(root.path()), vec![open(&card)]);

    assert_eq!(cancelled.outcome, CardOutcome::Cancelled);
    assert!(cancelled.files_copied < 20);
    assert_eq!(
        rest.totals(),
        (20 - cancelled.files_copied, cancelled.files_copied, 0)
    );
}

#[test]
fn more_cards_than_slots_all_finish() {
    let root = TempDir::new().unwrap();
    let cards = (0..MAX_CONCURRENT_CARDS + 2)
        .map(|number| {
            let name = format!("card{number}");
            open(&make_card(root.path(), &name, &format!("{name}_"), 3, 100))
        })
        .collect();

    let run = ingest(plan_in(root.path()), cards);

    assert_eq!(run.totals(), (21, 0, 0));
}

#[test]
fn never_writes_to_a_card() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 100);
    let before = files_below(&card);
    let (sender, _receiver) = mpsc::sync_channel(16);
    let plan = IngestPlan::new(card.join("DCIM/out"), root.path().join("ledger.sqlite"));
    let mut session = IngestSession::start(plan, sender).unwrap();

    let rejected = session.add_cards(vec![open(&card)]);

    assert!(matches!(
        rejected[0].reason,
        IngestError::DestinationOnCard { .. }
    ));
    assert!(session.finish().is_empty());
    assert_eq!(files_below(&card), before);
}

#[test]
fn pulling_a_card_mid_run_reports_it_removed() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 50, 100_000);
    let limit = ReadLimit::megabytes_per_second(2).unwrap();
    let (sender, receiver) = mpsc::sync_channel(16);
    let mut session = IngestSession::start(plan_in(root.path()), sender).unwrap();
    session.add_cards(vec![open(&card).with_read_limit(limit)]);

    let mut events = Vec::new();
    for event in receiver {
        let first_copy = matches!(event, IngestEvent::FileCopied { .. })
            && !events
                .iter()
                .any(|seen| matches!(seen, IngestEvent::FileCopied { .. }));
        if first_copy {
            fs::rename(&card, root.path().join("pulled")).unwrap();
        }
        let ended = matches!(event, IngestEvent::CardRemoved { .. });
        events.push(event);
        if ended {
            break;
        }
    }

    assert_eq!(session.finish()[0].outcome, CardOutcome::Removed);
}

#[test]
fn reads_capture_facts_and_a_preview_from_real_nefs() {
    let samples = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("ee-samples/nef"))
        .and_then(|folder| fs::read_dir(folder).ok());
    let Some(sample) = samples.and_then(|entries| {
        entries
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|extension| extension == "NEF"))
    }) else {
        eprintln!("no sample NEFs; skipping");
        return;
    };
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    fs::create_dir_all(card.join("DCIM/100NCZ_6")).unwrap();
    fs::copy(&sample, card.join("DCIM/100NCZ_6/_DSC0001.NEF")).unwrap();
    let plan = IngestPlan {
        layout: Layout::new("{date:%Y}/{camera}", "{date:%Y%m%d}_{filename}").unwrap(),
        ..plan_in(root.path())
    };

    let run = ingest(plan, vec![open(&card)]);

    let (record, preview) = run
        .events
        .iter()
        .find_map(|event| match event {
            IngestEvent::FileCopied {
                record,
                preview_jpeg,
                ..
            } => Some((record, preview_jpeg.as_ref().unwrap())),
            _ => None,
        })
        .unwrap();
    assert!(record.capture_time.is_some());
    assert!(record.camera.model.is_some());
    assert!(preview.starts_with(&[0xFF, 0xD8]));
    assert!(record.path.to_string_lossy().contains("NIKON Z 6"));
    assert_eq!(fs::read(&record.path).unwrap(), fs::read(&sample).unwrap());
}
