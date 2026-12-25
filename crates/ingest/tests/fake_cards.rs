use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};
use photorig_core::{CardId, ImageRecord, IngestEvent};
use photorig_ingest::{
    Card, CardOutcome, CardSummary, IngestError, IngestPlan, IngestSession, Layout,
    MAX_CONCURRENT_CARDS, MetadataOutput, survey_card,
};
use tempfile::TempDir;

const KILLED_CHILD_ROOT: &str = "PHOTORIG_INGEST_KILL_TEST_ROOT";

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

    fn records(&self) -> Vec<&ImageRecord> {
        self.events
            .iter()
            .filter_map(|event| match event {
                IngestEvent::FileCopied { record, .. } => Some(record),
                _ => None,
            })
            .collect()
    }

    #[cfg(unix)]
    fn failed_files(&self) -> Vec<(String, String)> {
        self.events
            .iter()
            .filter_map(|event| match event {
                IngestEvent::FileFailed { name, error, .. } => Some((name.clone(), error.clone())),
                _ => None,
            })
            .collect()
    }

    fn totals(&self) -> (u32, u32, u32) {
        self.summaries.iter().fold((0, 0, 0), |totals, summary| {
            (
                totals.0 + summary.counts.copied,
                totals.1 + summary.counts.already_there,
                totals.2 + summary.counts.failed,
            )
        })
    }
}

fn ingest(plan: IngestPlan, cards: Vec<Card>) -> Run {
    ingest_with_a_consumer_this_slow(Duration::ZERO, plan, cards)
}

fn ingest_with_a_consumer_this_slow(
    delay_per_event: Duration,
    plan: IngestPlan,
    cards: Vec<Card>,
) -> Run {
    let (sender, receiver) = mpsc::sync_channel(0);
    let collector = thread::spawn(move || {
        receiver
            .into_iter()
            .inspect(|_| thread::sleep(delay_per_event))
            .collect::<Vec<_>>()
    });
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
                relative.to_string_lossy().replace('\\', "/"),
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

fn add_voice_memos_and_a_clip(card: &Path) {
    let name = card.file_name().unwrap().to_string_lossy().into_owned();
    for number in [2, 7, 11, 16, 20] {
        write_file(
            &card.join(format!("DCIM/100NCZ_6/{name}_{number:04}.WAV")),
            &content_of(&format!("{name}-memo"), number, 50_000),
        );
    }
    write_file(
        &card.join(format!("DCIM/100NCZ_6/{name}_0010_clip.MOV")),
        &content_of(&format!("{name}-clip"), 1, 9_000_000),
    );
}

fn lockstep_for_the_first_file_of_each_card(plan: IngestPlan, card_count: usize) -> IngestPlan {
    let barrier = Barrier::new(card_count);
    let arrivals = AtomicUsize::new(0);
    IngestPlan {
        metadata: Some(Box::new(move |_| {
            if arrivals.fetch_add(1, Ordering::SeqCst) < card_count {
                barrier.wait();
            }
            Ok(MetadataOutput::Unchanged)
        })),
        ..plan
    }
}

#[test]
fn three_cards_ingest_concurrently_with_events_in_filename_order() {
    let root = TempDir::new().unwrap();
    let cards: Vec<Card> = three_cards(root.path())
        .iter()
        .map(|card| open(card))
        .collect();
    let plan = lockstep_for_the_first_file_of_each_card(plan_in(root.path()), cards.len());

    let run = ingest(plan, cards.clone());

    assert_eq!(run.totals(), (60, 0, 0));
    for card in &cards {
        let copied = run.copied_source_paths(card.id());
        let mut in_filename_order = copied.clone();
        in_filename_order.sort();
        assert_eq!(copied.len(), 20);
        assert_eq!(copied, in_filename_order);
    }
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
        let cards = ["A", "B", "C"].map(|name| open(&root.join(name)));
        let delay = Duration::from_millis(5);
        ingest_with_a_consumer_this_slow(delay, numbered_plan_in(&root), cards.to_vec());
        return;
    }
    let root = TempDir::new().unwrap();
    let card_roots = three_cards(root.path());
    card_roots
        .iter()
        .for_each(|card| add_voice_memos_and_a_clip(card));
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
    let every_file = 3 * (20 + 5 + 1);
    let every_shot = 3 * (20 + 1);

    let cards = card_roots.iter().map(|card| open(card)).collect();
    let resumed = ingest(numbered_plan_in(root.path()), cards);

    let (copied, skipped, failed) = resumed.totals();
    assert_eq!((copied + skipped, failed), (every_file, 0));
    assert!(skipped > 0);
    let written = files_below(&destination);
    let originals: BTreeMap<String, Vec<u8>> = card_roots
        .iter()
        .flat_map(|card| files_below(card))
        .enumerate()
        .map(|(index, (_, content))| (index.to_string(), content))
        .collect();
    assert_eq!(sorted_contents(&written), sorted_contents(&originals));
    assert_eq!(written.len(), every_file as usize);
    assert!(written.keys().all(|name| !name.ends_with(".part")));
    assert_eq!(written, files_below(&root.path().join("backup")));
    let sequence_numbers: BTreeSet<&str> = written.keys().map(|name| &name[..4]).collect();
    assert_eq!(sequence_numbers.len(), every_shot as usize);
    assert!(
        written
            .keys()
            .filter_map(|name| name.strip_suffix(".WAV"))
            .all(|stem| written.contains_key(&format!("{stem}.NEF")))
    );
}

fn numbered_plan_in(root: &Path) -> IngestPlan {
    IngestPlan {
        layout: Layout::new("", "{seq}_{filename}").unwrap(),
        ..plan_in(root)
    }
}

fn plan_with_filters_in(root: &Path, filters: photorig_ingest::IngestFilters) -> IngestPlan {
    IngestPlan {
        filters,
        ..plan_in(root)
    }
}

#[test]
fn file_types_pick_raw_or_jpeg_shots_and_their_attachments() {
    let card_root = TempDir::new().unwrap();
    let card = card_root.path().join("card");
    write_file(&card.join("DCIM/100/DSC_0001.NEF"), b"raw one");
    write_file(&card.join("DCIM/100/DSC_0001.JPG"), b"jpeg one");
    write_file(&card.join("DCIM/100/DSC_0001.WAV"), b"memo one");
    write_file(&card.join("DCIM/100/DSC_0002.NEF"), b"raw two");
    write_file(&card.join("DCIM/100/DSC_0003.JPG"), b"jpeg three");
    write_file(&card.join("DCIM/100/DSC_0004.MOV"), b"clip");
    let runs: [(photorig_ingest::IngestFilters, u32, &[&str]); 3] = [
        (
            photorig_ingest::IngestFilters::default(),
            6,
            &[
                "DSC_0001.JPG",
                "DSC_0001.NEF",
                "DSC_0001.WAV",
                "DSC_0002.NEF",
                "DSC_0003.JPG",
                "DSC_0004.MOV",
            ],
        ),
        (
            photorig_ingest::IngestFilters {
                file_types: photorig_ingest::FileTypes::Raw,
                ..photorig_ingest::IngestFilters::default()
            },
            4,
            &[
                "DSC_0001.JPG",
                "DSC_0001.NEF",
                "DSC_0001.WAV",
                "DSC_0002.NEF",
            ],
        ),
        (
            photorig_ingest::IngestFilters {
                file_types: photorig_ingest::FileTypes::Jpeg,
                ..photorig_ingest::IngestFilters::default()
            },
            1,
            &["DSC_0003.JPG"],
        ),
    ];

    for (filters, copied, names) in runs {
        let run_root = TempDir::new().unwrap();
        let plan = IngestPlan {
            filters,
            ..IngestPlan::new(
                run_root.path().join("destination"),
                run_root.path().join("ledger.sqlite"),
            )
        };

        let run = ingest(plan, vec![open(&card)]);

        assert_eq!(run.totals(), (copied, 0, 0), "filters: {:?}", filters);
        let destination: Vec<String> = files_below(&run_root.path().join("destination"))
            .into_keys()
            .collect();
        assert_eq!(destination, names, "filters: {:?}", filters);
    }
}

#[cfg(unix)]
#[test]
fn lock_filters_copy_protected_or_unprotected_files() {
    use std::os::unix::fs::PermissionsExt;

    let card_root = TempDir::new().unwrap();
    let card = make_card(card_root.path(), "A", "_DSC", 3, 1000);
    let protected = card.join("DCIM/100NCZ_6/_DSC0002.NEF");
    fs::set_permissions(&protected, fs::Permissions::from_mode(0o444)).unwrap();
    let locked_only = photorig_ingest::IngestFilters {
        lock: photorig_ingest::LockFilter::LockedOnly,
        ..photorig_ingest::IngestFilters::default()
    };
    let unlocked_only = photorig_ingest::IngestFilters {
        lock: photorig_ingest::LockFilter::UnlockedOnly,
        ..photorig_ingest::IngestFilters::default()
    };

    for (filters, copied, names) in [
        (locked_only, 1, &["_DSC0002.NEF"][..]),
        (unlocked_only, 2, &["_DSC0001.NEF", "_DSC0003.NEF"][..]),
    ] {
        let run_root = TempDir::new().unwrap();
        let plan = IngestPlan {
            filters,
            ..IngestPlan::new(
                run_root.path().join("destination"),
                run_root.path().join("ledger.sqlite"),
            )
        };

        let run = ingest(plan, vec![open(&card)]);

        assert_eq!(run.totals(), (copied, 0, 0), "filters: {:?}", filters);
        let destination: Vec<String> = files_below(&run_root.path().join("destination"))
            .into_keys()
            .collect();
        assert_eq!(destination, names, "filters: {:?}", filters);
    }
    let _ = fs::set_permissions(&protected, fs::Permissions::from_mode(0o644));
}

#[cfg(unix)]
#[test]
fn a_raw_pair_locked_through_its_jpeg_is_a_locked_raw() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    write_file(&card.join("DCIM/100/DSC_0001.NEF"), b"raw");
    write_file(&card.join("DCIM/100/DSC_0001.JPG"), b"jpeg");
    write_file(&card.join("DCIM/100/DSC_0002.NEF"), b"other raw");
    let locked_jpeg = card.join("DCIM/100/DSC_0001.JPG");
    fs::set_permissions(&locked_jpeg, fs::Permissions::from_mode(0o444)).unwrap();
    let raw_and_locked = photorig_ingest::IngestFilters {
        file_types: photorig_ingest::FileTypes::Raw,
        lock: photorig_ingest::LockFilter::LockedOnly,
        ..photorig_ingest::IngestFilters::default()
    };

    let run = ingest(
        plan_with_filters_in(root.path(), raw_and_locked),
        vec![open(&card)],
    );

    assert_eq!(run.totals(), (2, 0, 0));
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(
        destination.keys().collect::<Vec<_>>(),
        ["DSC_0001.JPG", "DSC_0001.NEF"]
    );
    let _ = fs::set_permissions(&locked_jpeg, fs::Permissions::from_mode(0o644));
}

#[cfg(unix)]
#[test]
fn a_card_that_cannot_be_written_to_cannot_have_its_locks_told_apart() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 1000);
    let dcim = card.join("DCIM");
    fs::set_permissions(&dcim, fs::Permissions::from_mode(0o555)).unwrap();
    let locked_only = photorig_ingest::IngestFilters {
        lock: photorig_ingest::LockFilter::LockedOnly,
        ..photorig_ingest::IngestFilters::default()
    };
    let (sender, _receiver) = mpsc::sync_channel(16);
    let mut session =
        IngestSession::start(plan_with_filters_in(root.path(), locked_only), sender).unwrap();

    let rejected = session.add_cards(vec![open(&card)]);

    assert!(matches!(
        rejected[0].reason,
        photorig_ingest::IngestError::LocksUnreadable(_)
    ));
    assert!(session.finish().is_empty());
    assert!(!root.path().join("destination").exists());
    let _ = fs::set_permissions(&dcim, fs::Permissions::from_mode(0o755));
}

#[test]
fn without_incremental_ingest_a_card_copies_again_under_suffixed_names() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 1000);
    ingest(plan_in(root.path()), vec![open(&card)]);

    let again = ingest(
        plan_with_filters_in(
            root.path(),
            photorig_ingest::IngestFilters {
                skip_ingested: false,
                ..photorig_ingest::IngestFilters::default()
            },
        ),
        vec![open(&card)],
    );

    assert_eq!(again.totals(), (2, 0, 0));
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(destination.len(), 4);
    assert_eq!(destination["_DSC0001.NEF"], destination["_DSC0001_1.NEF"]);
    assert_eq!(destination["_DSC0002.NEF"], destination["_DSC0002_1.NEF"]);
}

#[test]
fn keeping_camera_names_copies_into_the_destination_and_suffixes_clashes() {
    let root = TempDir::new().unwrap();
    let first = make_card(root.path(), "A", "DSC_", 1, 1000);
    let second = make_card(root.path(), "B", "DSC_", 1, 1000);
    let keep_names = IngestPlan {
        layout: Layout::keeping_camera_names("").unwrap(),
        ..IngestPlan::new(
            root.path().join("destination"),
            root.path().join("ledger.sqlite"),
        )
    };

    let run = ingest(keep_names, vec![open(&first), open(&second)]);

    assert_eq!(run.totals(), (2, 0, 0));
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(
        destination.keys().collect::<Vec<_>>(),
        ["DSC_0001.NEF", "DSC_0001_1.NEF"]
    );
    let contents: BTreeSet<&Vec<u8>> = destination.values().collect();
    assert_eq!(
        contents,
        [content_of("A", 1, 1000), content_of("B", 1, 1000)]
            .iter()
            .collect::<BTreeSet<&Vec<u8>>>()
    );
}

#[test]
fn a_run_that_records_timings_reports_one_per_copied_file() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 100_000);
    write_file(
        &card.join("DCIM/100NCZ_6/_DSC0003.MOV"),
        &content_of("clip", 1, 300_000),
    );
    let plan = IngestPlan {
        record_timings: true,
        ..plan_in(root.path())
    };

    let run = ingest(plan, vec![open(&card)]);

    let timings: Vec<(String, photorig_core::FileTiming)> = run
        .events
        .iter()
        .filter_map(|event| match event {
            IngestEvent::FileTimed { name, timing, .. } => Some((name.clone(), *timing)),
            _ => None,
        })
        .collect();
    assert_eq!(timings.len(), 3);
    assert_eq!(timings[0].0, "_DSC0001.NEF");
    assert_eq!(timings[2].0, "_DSC0003.MOV");
    assert!(timings.iter().all(|(_, timing)| timing.bytes > 0));
    assert!(
        timings
            .iter()
            .all(|(_, timing)| timing.read > Duration::ZERO)
    );
    assert!(timings.iter().all(|(_, timing)| {
        timing.write > Duration::ZERO && timing.durability > Duration::ZERO
    }));
    assert!(
        timings
            .iter()
            .all(|(_, timing)| timing.verify > Duration::ZERO)
    );
    assert!(
        run.summaries
            .iter()
            .all(|summary| summary.counts.verified_from_cache == 0)
    );
    let totals = run
        .summaries
        .iter()
        .map(|summary| summary.timing)
        .fold(photorig_core::FileTiming::default(), |sum, timing| {
            sum + timing
        });
    assert_eq!(
        totals.bytes,
        run.summaries
            .iter()
            .map(|summary| summary.bytes_copied)
            .sum()
    );
}

#[test]
fn a_run_that_does_not_record_timings_sends_none() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 100);

    let run = ingest(plan_in(root.path()), vec![open(&card)]);

    assert!(
        !run.events
            .iter()
            .any(|event| matches!(event, IngestEvent::FileTimed { .. }))
    );
    assert_eq!(run.summaries[0].timing.bytes, 200);
}

#[test]
fn files_published_but_never_recorded_are_adopted_instead_of_duplicated() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 3, 1000);
    write_file(&card.join("DCIM/100NCZ_6/_DSC0001.WAV"), b"memo");
    write_file(&card.join("DCIM/100NCZ_6/_DSC0009.MOV"), b"clip");
    ingest(plan_in(root.path()), vec![open(&card)]);
    fs::remove_file(root.path().join("ledger.sqlite")).unwrap();
    fs::remove_file(root.path().join("backup/_DSC0002.NEF")).unwrap();
    write_file(&root.path().join("backup/_DSC0002.NEF.part"), b"half");

    let again = ingest(plan_in(root.path()), vec![open(&card)]);

    assert_eq!(again.totals(), (5, 0, 0));
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(destination.len(), 5);
    assert_eq!(destination, files_below(&root.path().join("backup")));
}

#[test]
fn equal_names_from_different_cards_never_overwrite_each_other() {
    let root = TempDir::new().unwrap();
    let first = make_card(root.path(), "A", "DSC_", 10, 1000);
    let second = make_card(root.path(), "B", "DSC_", 10, 1000);
    write_file(&first.join("DCIM/100NCZ_6/DSC_0099.MOV"), b"first clip");
    write_file(&second.join("DCIM/100NCZ_6/DSC_0099.MOV"), b"second clip");
    let identical_to_first = root.path().join("C");
    for (name, content) in files_below(&first) {
        write_file(&identical_to_first.join(name), &content);
    }

    let run = ingest(
        plan_in(root.path()),
        vec![open(&first), open(&second), open(&identical_to_first)],
    );

    assert_eq!(run.totals(), (33, 0, 0));
    let destination = files_below(&root.path().join("destination"));
    assert_eq!(destination.len(), 33);
    assert!(destination.contains_key("DSC_0001.NEF"));
    assert!(destination.contains_key("DSC_0001_2.NEF"));
    assert!(destination.contains_key("DSC_0099_2.MOV"));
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
fn two_sessions_at_once_never_give_two_shots_one_sequence_number() {
    let root = TempDir::new().unwrap();
    let cards = ["A", "B"].map(|name| make_card(root.path(), name, "_DSC", 2, 100));
    let (sender, events) = mpsc::sync_channel(64);
    let mut sessions = cards
        .each_ref()
        .map(|_| IngestSession::start(numbered_plan_in(root.path()), sender.clone()).unwrap());

    for (session, card) in sessions.iter_mut().zip(&cards) {
        assert!(session.add_cards(vec![open(card)]).is_empty());
    }
    for session in sessions {
        session.finish();
    }
    drop((sender, events));

    let names: Vec<String> = files_below(&root.path().join("destination"))
        .into_keys()
        .collect();
    assert_eq!(
        names,
        [
            "0001__DSC0001.NEF",
            "0002__DSC0002.NEF",
            "0003__DSC0001.NEF",
            "0004__DSC0002.NEF",
        ]
    );
}

// The metadata writer runs while a name is claimed and before anything is written under it.
fn copy_in_two_sessions_that_claim_at_once(root: &Path, files: [&str; 2]) -> Vec<CardSummary> {
    let barrier = Arc::new(Barrier::new(files.len()));
    let (sender, events) = mpsc::sync_channel(64);
    let sessions: Vec<IngestSession> = files
        .iter()
        .enumerate()
        .map(|(position, file)| {
            let card = root.join(format!("card{position}"));
            write_file(&card.join(file), &content_of(file, position as u32, 1_000));
            let barrier = Arc::clone(&barrier);
            let claims = AtomicUsize::new(0);
            let plan = IngestPlan {
                metadata: Some(Box::new(move |_| {
                    if claims.fetch_add(1, Ordering::SeqCst) == 0 {
                        barrier.wait();
                    }
                    Ok(MetadataOutput::Unchanged)
                })),
                ..plan_in(root)
            };
            let mut session = IngestSession::start(plan, sender.clone()).unwrap();
            assert!(session.add_cards(vec![open(&card)]).is_empty());
            session
        })
        .collect();
    let summaries = sessions
        .into_iter()
        .flat_map(IngestSession::finish)
        .collect();
    drop((sender, events));
    summaries
}

#[test]
fn two_sessions_claiming_one_name_at_once_keep_both_photos_apart() {
    for files in [["IMG.NEF", "IMG.NEF"], ["IMG.NEF", "IMG.JPG"]] {
        let root = TempDir::new().unwrap();

        let summaries = copy_in_two_sessions_that_claim_at_once(root.path(), files);

        let copied: Vec<(u32, u32)> = summaries
            .iter()
            .map(|summary| (summary.counts.copied, summary.counts.failed))
            .collect();
        assert_eq!(copied, [(1, 0), (1, 0)], "{files:?}");
        for folder in ["destination", "backup"] {
            let written = files_below(&root.path().join(folder));
            let stems: BTreeSet<&str> = written
                .keys()
                .map(|name| name.split_once('.').unwrap().0)
                .collect();
            assert_eq!(stems, BTreeSet::from(["IMG", "IMG_1"]), "{files:?}");
            let mut sources: Vec<Vec<u8>> = (0..2)
                .map(|position| content_of(files[position], position as u32, 1_000))
                .collect();
            sources.sort();
            assert_eq!(sorted_contents(&written), sources, "{files:?}");
        }
    }
}

#[test]
fn a_raw_jpeg_and_voice_memo_are_one_record_with_a_shared_name_and_a_sidecar() {
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    write_file(&card.join("DCIM/100ND5/DSC_0001.NEF"), b"raw");
    write_file(&card.join("DCIM/100ND5/DSC_0001.JPG"), b"jpeg");
    write_file(&card.join("DCIM/100ND5/DSC_0001.WAV"), b"memo");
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

    let records = run.records();
    assert_eq!(records.len(), 1);
    assert!(records[0].path.ends_with("destination/card/001.NEF"));
    let companion = records[0].companion.as_ref().unwrap();
    assert!(companion.ends_with("destination/card/001.JPG"));
    let voice_memo = records[0].voice_memo.as_ref().unwrap();
    assert!(voice_memo.ends_with("destination/card/001.WAV"));
    assert_eq!(run.totals(), (3, 0, 0));
    let destination = files_below(&root.path().join("destination/card"));
    assert_eq!(destination["001.NEF"], b"raw");
    assert_eq!(destination["001.JPG"], b"jpeg+iptc");
    assert_eq!(destination["001.WAV"], b"memo");
    assert_eq!(destination["001.xmp"], b"<xmp/>");
}

#[test]
fn a_heif_beside_its_raw_is_its_companion_and_the_raw_alone_is_described() {
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    write_file(&card.join("DCIM/100NCZ_8/DSC_0001.NEF"), b"raw");
    write_file(&card.join("DCIM/100NCZ_8/DSC_0001.HIF"), b"heif");
    let plan = IngestPlan {
        layout: Layout::new("{card}", "{seq:3}").unwrap(),
        metadata: Some(Box::new(|file| {
            let extension = file.destination.extension().unwrap().to_string_lossy();
            Ok(MetadataOutput::Sidecar(extension.into_owned().into_bytes()))
        })),
        ..plan_in(root.path())
    };

    let run = ingest(plan, vec![open(&card)]);

    let records = run.records();
    assert_eq!(records.len(), 1);
    let companion = records[0].companion.as_ref().unwrap();
    assert!(companion.ends_with("destination/card/001.HIF"));
    let destination = files_below(&root.path().join("destination/card"));
    assert_eq!(destination["001.HIF"], b"heif");
    assert_eq!(destination["001.xmp"], b"NEF");
}

// An EXIF block holding only DateTimeOriginal, the recording time.
fn exif_of_the_recording_time() -> Vec<u8> {
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    tiff.extend([1, 0, 0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
    tiff.extend([1, 0, 0x03, 0x90, 2, 0, 20, 0, 0, 0, 44, 0, 0, 0, 0, 0, 0, 0]);
    tiff.extend(b"2026:12:01 09:30:00\0");
    tiff
}

// Adobe Photoshop File Formats Specification: the header of a PSB, then its EXIF image resource.
fn psb_taken_at_the_recording_time() -> Vec<u8> {
    let exif = exif_of_the_recording_time();
    let length = u32::try_from(exif.len()).unwrap().to_be_bytes();
    let resource = [b"8BIM\x04\x22\0\0".as_slice(), &length, &exif].concat();
    let mut psb = b"8BPS\0\x02\0\0\0\0\0\0\0\x03".to_vec();
    psb.extend([0, 0, 0, 1, 0, 0, 0, 1, 0, 8, 0, 3, 0, 0, 0, 0]);
    psb.extend(u32::try_from(resource.len()).unwrap().to_be_bytes());
    psb.extend(resource);
    psb
}

fn plan_filing_by_date(root: &Path) -> IngestPlan {
    IngestPlan {
        backup: None,
        layout: Layout::new("{date}", "{filename}").unwrap(),
        metadata: Some(Box::new(|file| {
            let card_sidecar = file.card_sidecar.unwrap_or_default();
            Ok(MetadataOutput::Sidecar(
                [card_sidecar, b"+template"].concat(),
            ))
        })),
        ..plan_in(root)
    }
}

#[test]
fn a_photoshop_file_lands_as_a_photo_filed_by_its_capture_time() {
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    write_file(
        &card.join("DCIM/100ND5/EDIT.PSB"),
        &psb_taken_at_the_recording_time(),
    );

    let run = ingest(plan_filing_by_date(root.path()), vec![open(&card)]);

    let records = run.records();
    assert_eq!(records.len(), 1);
    assert!(records[0].path.ends_with("destination/2026-12-01/EDIT.PSB"));
    assert_eq!(records[0].capture_time, Some(recording_time()));
    let sidecar = root.path().join("destination/2026-12-01/EDIT.PSB.xmp");
    assert_eq!(fs::read(sidecar).unwrap(), b"+template");
}

#[test]
fn a_photoshop_file_does_not_land_beside_a_sidecar_left_under_its_name() {
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    write_file(&card.join("DCIM/100ND5/EDIT.PSB"), b"small");
    write_file(&card.join("DCIM/100ND5/LARGE.PSB"), b"large");
    fs::File::options()
        .write(true)
        .open(card.join("DCIM/100ND5/LARGE.PSB"))
        .unwrap()
        .set_len(300 << 20)
        .unwrap();
    let destination = root.path().join("destination");
    write_file(&destination.join("EDIT.PSB.xmp"), b"another caption");
    write_file(&destination.join("LARGE.PSB.xmp"), b"another caption");

    let run = ingest(
        plan_writing_a_sidecar_naming_its_file(root.path()),
        vec![open(&card)],
    );

    assert_eq!(run.totals(), (2, 0, 0));
    assert!(destination.join("EDIT_1.PSB.xmp").is_file());
    assert!(destination.join("LARGE_1.PSB.xmp").is_file());
}

// Larger than a picture that is read whole, so it is copied in chunks.
#[test]
fn a_large_photoshop_file_lands_with_its_sidecar_and_voice_memo() {
    const LARGE: u64 = 300 << 20;
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    let picture = card.join("DCIM/100ND5/EDIT.PSB");
    write_file(&picture, &psb_taken_at_the_recording_time());
    fs::File::options()
        .write(true)
        .open(&picture)
        .unwrap()
        .set_len(LARGE)
        .unwrap();
    write_file(&card.join("DCIM/100ND5/EDIT.xmp"), b"<xmp/>");
    write_file(&card.join("DCIM/100ND5/EDIT.WAV"), b"memo");
    let folder = root.path().join("destination/2026-12-01");
    write_file(&folder.join("EDIT.NEF"), b"another photo");

    let run = ingest(plan_filing_by_date(root.path()), vec![open(&card)]);

    assert_eq!(run.totals(), (3, 0, 0));
    let records = run.records();
    assert_eq!(records.len(), 1);
    assert!(
        records[0]
            .path
            .ends_with("destination/2026-12-01/EDIT_1.PSB")
    );
    assert_eq!(records[0].capture_time, Some(recording_time()));
    assert_eq!(records[0].file_size, LARGE);
    let voice_memo = records[0].voice_memo.as_ref().unwrap();
    assert!(voice_memo.ends_with("destination/2026-12-01/EDIT_1.WAV"));
    assert_eq!(
        fs::metadata(folder.join("EDIT_1.PSB")).unwrap().len(),
        LARGE
    );
    assert_eq!(fs::read(folder.join("EDIT_1.WAV")).unwrap(), b"memo");
    assert_eq!(
        fs::read(folder.join("EDIT_1.PSB.xmp")).unwrap(),
        b"<xmp/>+template"
    );
    let again = ingest(plan_filing_by_date(root.path()), vec![open(&card)]);
    assert_eq!(again.totals(), (0, 3, 0));
}

#[test]
fn nothing_in_dcim_is_left_behind() {
    let root = TempDir::new().unwrap();
    let card = root.path().join("card");
    let on_the_card: [(&str, &[u8]); 8] = [
        ("DCIM/100ND5/DSC_0001.NEF", b"raw"),
        ("DCIM/100ND5/DSC_0001.WAV", b"memo"),
        ("DCIM/100ND5/DSC_0002.MOV", b"movie"),
        ("DCIM/100ND5/DSC_0003.MP4", b"another movie"),
        ("DCIM/100ND5/DSC_0004.WAV", b"memo without a photo"),
        ("DCIM/100ND5/DSC_0005.NDF", b"dust reference"),
        ("DCIM/100ND5/README", b"no extension"),
        ("DCIM/NC_FLLST.DAT", b"camera index"),
    ];
    for (relative_path, content) in on_the_card {
        write_file(&card.join(relative_path), content);
    }
    let plan = IngestPlan {
        layout: Layout::new("", "{seq}_{filename}").unwrap(),
        ..plan_in(root.path())
    };

    let run = ingest(plan, vec![open(&card)]);

    let names: Vec<String> = files_below(&root.path().join("destination"))
        .into_keys()
        .collect();
    assert_eq!(
        names,
        [
            "0001_DSC_0001.NEF",
            "0001_DSC_0001.WAV",
            "0002_DSC_0002.MOV",
            "0003_DSC_0003.MP4",
            "0004_DSC_0004.WAV",
            "DSC_0005.NDF",
            "NC_FLLST.DAT",
            "README",
        ]
    );
    assert_eq!(run.totals(), (8, 0, 0));
}

#[test]
fn clips_outside_dcim_are_new_on_a_card_ingested_before_and_clash_free_across_cards() {
    let temp = tempfile::tempdir().unwrap();
    let clip = "PRIVATE/M4ROOT/CLIP/C0001.MP4";
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    write_file(&first.join("DCIM/100MSDCF/DSC00001.ARW"), b"raw");
    ingest(plan_in(temp.path()), vec![open(&first)]);
    write_file(&first.join(clip), b"first clip");
    write_file(&second.join(clip), b"second clip, longer");

    let run = ingest(plan_in(temp.path()), vec![open(&first), open(&second)]);

    assert_eq!(run.totals(), (2, 1, 0));
    let copied = files_below(&temp.path().join("destination"));
    assert_eq!(
        sorted_contents(&copied),
        [
            b"first clip".to_vec(),
            b"raw".to_vec(),
            b"second clip, longer".to_vec()
        ]
    );
}

#[test]
fn a_video_reaches_every_destination_lands_as_a_record_and_counts_once() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 1000);
    let clip = movie_recorded_at(recording_time(), 13_000_000);
    write_file(&card.join("DCIM/100NCZ_6/_DSC0003.MOV"), &clip);
    let bytes_on_the_card = 2000 + clip.len() as u64;

    let run = ingest(plan_in(root.path()), vec![open(&card)]);

    let listed = run.events.iter().find_map(|event| match event {
        IngestEvent::CardListed {
            files, total_bytes, ..
        } => Some((files.len(), *total_bytes)),
        _ => None,
    });
    assert_eq!(listed, Some((3, bytes_on_the_card)));
    let video = run.records()[2];
    assert!(video.path.ends_with("destination/_DSC0003.MOV"));
    assert_eq!(video.file_size, clip.len() as u64);
    assert_eq!(
        video.capture_time,
        Some(Local.from_utc_datetime(&recording_time()).naive_local())
    );
    let last_progress = run.events.iter().rev().find_map(|event| match event {
        IngestEvent::Progress {
            files_done,
            files_total,
            bytes_done,
            ..
        } => Some((*files_done, *files_total, *bytes_done)),
        _ => None,
    });
    assert_eq!(last_progress, Some((3, 3, bytes_on_the_card)));
    assert_eq!(run.totals(), (3, 0, 0));
    assert_eq!(run.summaries[0].bytes_copied, bytes_on_the_card);
    for folder in ["destination", "backup"] {
        assert_eq!(files_below(&root.path().join(folder))["_DSC0003.MOV"], clip);
    }
    let again = ingest(plan_in(root.path()), vec![open(&card)]);
    assert_eq!(again.totals(), (0, 3, 0));
    let skipped = again
        .events
        .iter()
        .filter(|event| matches!(event, IngestEvent::FileSkipped { .. }))
        .count();
    assert_eq!(skipped, 3);
}

fn recording_time() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, 1)
        .unwrap()
        .and_hms_opt(9, 30, 0)
        .unwrap()
}

// ISO/IEC 14496-12: a movie box holding only its header, then the media.
fn movie_recorded_at(utc: NaiveDateTime, media_bytes: usize) -> Vec<u8> {
    let epoch = NaiveDate::from_ymd_opt(1904, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let created = u32::try_from((utc - epoch).num_seconds()).unwrap();
    let header: Vec<u8> = [0, created, created, 1000, 75_000]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    let movie = boxed(b"moov", &boxed(b"mvhd", &header));
    [movie, boxed(b"mdat", &content_of("clip", 1, media_bytes))].concat()
}

fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len() + 8).unwrap();
    [&length.to_be_bytes()[..], name, body].concat()
}

fn card_with_a_raw_and_a_video_of_one_name(root: &Path) -> PathBuf {
    let card = make_card(root, "A", "_DSC", 1, 1000);
    write_file(&card.join("DCIM/100NCZ_6/_DSC0001.MOV"), b"clip");
    card
}

fn plan_writing_a_sidecar_naming_its_file(root: &Path) -> IngestPlan {
    IngestPlan {
        metadata: Some(Box::new(|file| {
            let name = file.destination.file_name().unwrap().to_string_lossy();
            Ok(MetadataOutput::Sidecar(format!("<{name}/>").into_bytes()))
        })),
        ..plan_in(root)
    }
}

#[test]
fn a_video_takes_the_template_into_a_sidecar_the_raw_of_its_name_never_shares() {
    let root = TempDir::new().unwrap();
    let card = card_with_a_raw_and_a_video_of_one_name(root.path());

    let run = ingest(
        plan_writing_a_sidecar_naming_its_file(root.path()),
        vec![open(&card)],
    );

    assert_eq!(run.totals(), (2, 0, 0));
    for folder in ["destination", "backup"] {
        let files = files_below(&root.path().join(folder));
        assert_eq!(files["_DSC0001.xmp"], b"<_DSC0001.NEF/>");
        assert_eq!(files["_DSC0001.MOV.xmp"], b"<_DSC0001.MOV/>");
        assert_eq!(files.len(), 4);
    }
}

#[test]
fn copying_a_video_again_leaves_its_edited_sidecar_alone() {
    let root = TempDir::new().unwrap();
    let card = card_with_a_raw_and_a_video_of_one_name(root.path());
    ingest(
        plan_writing_a_sidecar_naming_its_file(root.path()),
        vec![open(&card)],
    );
    let sidecar = root.path().join("destination/_DSC0001.MOV.xmp");
    write_file(&sidecar, b"<edited/>");
    let everything_again = IngestPlan {
        filters: photorig_ingest::IngestFilters {
            skip_ingested: false,
            ..photorig_ingest::IngestFilters::default()
        },
        ..plan_writing_a_sidecar_naming_its_file(root.path())
    };

    let run = ingest(everything_again, vec![open(&card)]);

    assert_eq!(run.totals(), (2, 0, 0));
    assert_eq!(fs::read(sidecar).unwrap(), b"<edited/>");
    assert!(metadata_skipped(&run).is_empty());
}

#[test]
fn a_sidecar_already_under_a_videos_name_is_kept_and_reported() {
    let root = TempDir::new().unwrap();
    let card = card_with_a_raw_and_a_video_of_one_name(root.path());
    let sidecar = root.path().join("destination/_DSC0001.MOV.xmp");
    write_file(&sidecar, b"<someone elses/>");

    let run = ingest(
        plan_writing_a_sidecar_naming_its_file(root.path()),
        vec![open(&card)],
    );

    assert_eq!(fs::read(sidecar).unwrap(), b"<someone elses/>");
    assert_eq!(metadata_skipped(&run), ["_DSC0001.MOV"]);
    assert_eq!(run.records().len(), 2);
    assert_eq!(run.totals(), (2, 0, 0));
}

fn metadata_skipped(run: &Run) -> Vec<String> {
    run.events
        .iter()
        .filter_map(|event| match event {
            IngestEvent::MetadataSkipped { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_voice_memo_recorded_after_ingest_joins_its_photo() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 1000);
    ingest(plan_in(root.path()), vec![open(&card)]);
    write_file(&card.join("DCIM/100NCZ_6/_DSC0002.WAV"), b"late memo");

    let again = ingest(plan_in(root.path()), vec![open(&card)]);

    assert_eq!(again.totals(), (1, 2, 0));
    let voice_memo = again.records()[0].voice_memo.clone().unwrap();
    assert!(voice_memo.ends_with("destination/_DSC0002.WAV"));
    let names: Vec<String> = files_below(&root.path().join("destination"))
        .into_keys()
        .collect();
    assert_eq!(names, ["_DSC0001.NEF", "_DSC0002.NEF", "_DSC0002.WAV"]);
}

#[test]
fn a_sidecar_on_the_card_follows_its_photo_unless_the_metadata_writer_replaces_it() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 1, 100);
    write_file(&card.join("DCIM/100NCZ_6/_DSC0001.xmp"), b"from card");
    let as_is = IngestPlan {
        layout: Layout::new("as_is", "renamed").unwrap(),
        ..plan_in(root.path())
    };
    ingest(as_is, vec![open(&card)]);
    let seen_by_writer = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&seen_by_writer);
    let merged = IngestPlan {
        layout: Layout::new("merged", "renamed").unwrap(),
        metadata: Some(Box::new(move |file| {
            *recorded.lock().unwrap() = file.card_sidecar.map(<[u8]>::to_vec);
            Ok(MetadataOutput::Sidecar(b"merged".into()))
        })),
        ledger_path: root.path().join("other-ledger.sqlite"),
        ..plan_in(root.path())
    };

    ingest(merged, vec![open(&card)]);
    let both_rewritten = IngestPlan {
        layout: Layout::new("rewritten", "renamed").unwrap(),
        metadata: Some(Box::new(|_| {
            Ok(MetadataOutput::RewrittenFileAndCardSidecar {
                file: b"holding it".to_vec(),
                card_sidecar: b"without it".to_vec(),
            })
        })),
        ledger_path: root.path().join("third-ledger.sqlite"),
        ..plan_in(root.path())
    };
    ingest(both_rewritten, vec![open(&card)]);

    let destination = files_below(&root.path().join("destination"));
    assert_eq!(destination["as_is/renamed.xmp"], b"from card");
    assert_eq!(destination["merged/renamed.xmp"], b"merged");
    assert_eq!(destination["rewritten/renamed.NEF"], b"holding it");
    assert_eq!(destination["rewritten/renamed.xmp"], b"without it");
    assert_eq!(*seen_by_writer.lock().unwrap(), Some(b"from card".to_vec()));
}

#[test]
fn cancelling_stops_early_and_the_next_run_copies_the_rest() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 1, 1000);
    write_file(
        &card.join("DCIM/100NCZ_6/_DSC0002.MOV"),
        &content_of("clip", 1, 9_000_000),
    );
    write_file(&card.join("DCIM/100NCZ_6/_DSC0003.NEF"), b"later");
    let (sender, receiver) = mpsc::sync_channel(0);
    let mut session = IngestSession::start(plan_in(root.path()), sender).unwrap();
    session.add_cards(vec![open(&card)]);
    receiver
        .iter()
        .find(|event| matches!(event, IngestEvent::FileCopied { .. }))
        .unwrap();

    session.cancel();
    let drain = thread::spawn(move || receiver.into_iter().count());
    let cancelled = session.finish().remove(0);
    drain.join().unwrap();

    assert_eq!(cancelled.outcome, CardOutcome::Cancelled);
    assert_eq!((cancelled.counts.copied, cancelled.counts.failed), (1, 0));
    let names: Vec<String> = files_below(&root.path().join("destination"))
        .into_keys()
        .collect();
    assert_eq!(names, ["_DSC0001.NEF"]);
    let rest = ingest(plan_in(root.path()), vec![open(&card)]);
    assert_eq!(rest.totals(), (2, 1, 0));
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
    let (sender, receiver) = mpsc::sync_channel(0);
    let mut session = IngestSession::start(plan_in(root.path()), sender).unwrap();
    session.add_cards(vec![open(&card)]);

    receiver
        .iter()
        .find(|event| matches!(event, IngestEvent::FileCopied { .. }))
        .unwrap();
    fs::rename(&card, root.path().join("pulled")).unwrap();
    receiver
        .iter()
        .find(|event| matches!(event, IngestEvent::CardRemoved { .. }))
        .unwrap();

    assert_eq!(session.finish()[0].outcome, CardOutcome::Removed);
}

#[test]
fn reads_capture_facts_and_a_preview_from_real_nefs() {
    let samples = std::env::var_os("PHOTORIG_SAMPLES").and_then(|folder| fs::read_dir(folder).ok());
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

#[cfg(unix)]
#[test]
fn a_photo_is_copied_when_its_voice_memo_cannot_be_read_and_the_memo_is_reported() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 1000);
    let memo = card.join("DCIM/100NCZ_6/_DSC0001.WAV");
    write_file(&memo, b"memo");
    fs::set_permissions(&memo, fs::Permissions::from_mode(0o000)).unwrap();

    let run = ingest(plan_in(root.path()), vec![open(&card)]);

    assert_eq!(run.totals(), (2, 0, 1));
    assert!(
        run.records()
            .iter()
            .all(|record| record.voice_memo.is_none())
    );
    let failures = run.failed_files();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].0, "_DSC0001.WAV");
    assert!(failures[0].1.contains("_DSC0001.WAV"));

    fs::set_permissions(&memo, fs::Permissions::from_mode(0o644)).unwrap();
    let again = ingest(plan_in(root.path()), vec![open(&card)]);

    assert_eq!(again.totals(), (1, 2, 0));
    let names: Vec<String> = files_below(&root.path().join("destination"))
        .into_keys()
        .collect();
    assert_eq!(names, ["_DSC0001.NEF", "_DSC0001.WAV", "_DSC0002.NEF"]);
}

#[cfg(unix)]
#[test]
fn every_file_that_fails_is_reported_by_its_name_with_the_reason() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 2, 1000);
    let clip = card.join("DCIM/100NCZ_6/_DSC0009.MOV");
    write_file(&clip, b"clip");
    for unreadable in ["_DSC0002.NEF", "_DSC0009.MOV"] {
        let path = card.join("DCIM/100NCZ_6").join(unreadable);
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    }

    let run = ingest(plan_in(root.path()), vec![open(&card)]);

    let failures = run.failed_files();
    let names: Vec<&str> = failures.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["_DSC0002.NEF", "_DSC0009.MOV"]);
    for (name, reason) in &failures {
        assert!(
            reason.starts_with("cannot read ") && reason.contains(name.as_str()),
            "{reason}"
        );
    }
}

#[test]
fn cancelling_one_card_leaves_the_others_copying() {
    let root = TempDir::new().unwrap();
    let cards = ["A", "B"].map(|name| open(&make_card(root.path(), name, name, 40, 1000)));
    let cancelled_card = cards[0].id();
    let (sender, receiver) = mpsc::sync_channel(0);
    let mut session = IngestSession::start(plan_in(root.path()), sender).unwrap();
    let collector = thread::spawn(move || {
        let mut copied_before_cancelling = Vec::new();
        for event in receiver.iter() {
            let is_copy = matches!(event, IngestEvent::FileCopied { .. });
            copied_before_cancelling.push(event);
            if is_copy {
                break;
            }
        }
        (copied_before_cancelling, receiver)
    });
    assert!(session.add_cards(cards.to_vec()).is_empty());
    let (_, receiver) = collector.join().unwrap();

    session.cancel_card(cancelled_card);
    let drain = thread::spawn(move || receiver.into_iter().count());
    let summaries = session.finish();
    drain.join().unwrap();

    let of = |card: CardId| {
        summaries
            .iter()
            .find(|summary| summary.card == card)
            .unwrap()
    };
    assert_eq!(of(cancelled_card).outcome, CardOutcome::Cancelled);
    assert!(of(cancelled_card).counts.copied < 40);
    assert_eq!(of(cards[1].id()).outcome, CardOutcome::Completed);
    assert_eq!(of(cards[1].id()).counts.copied, 40);
}

#[test]
fn the_same_card_ingested_to_a_new_destination_is_copied_there() {
    let root = TempDir::new().unwrap();
    let card = make_card(root.path(), "A", "_DSC", 3, 1000);
    ingest(plan_in(root.path()), vec![open(&card)]);
    let second_destination = root.path().join("second destination");
    let to_the_second = IngestPlan {
        destination: second_destination.clone(),
        backup: None,
        ..plan_in(root.path())
    };

    let second = ingest(to_the_second, vec![open(&card)]);
    let again_to_the_first = ingest(plan_in(root.path()), vec![open(&card)]);

    assert_eq!(second.totals(), (3, 0, 0));
    assert_eq!(files_below(&second_destination).len(), 3);
    assert_eq!(again_to_the_first.totals(), (0, 3, 0));
}

const CONCURRENT_SESSION_TRIALS: usize = 20;

fn ingest_in_its_own_session(plan: IngestPlan, card: Card, start_together: &Barrier) -> Run {
    let (sender, receiver) = mpsc::sync_channel(0);
    let collector = thread::spawn(move || receiver.into_iter().collect::<Vec<_>>());
    let mut session = IngestSession::start(plan, sender).unwrap();
    start_together.wait();
    let rejected = session.add_cards(vec![card]);
    assert!(
        rejected.is_empty(),
        "{:?}",
        rejected
            .iter()
            .map(|card| card.reason.to_string())
            .collect::<Vec<_>>()
    );
    let summaries = session.finish();
    Run {
        events: collector.join().unwrap(),
        summaries,
    }
}

#[test]
fn two_sessions_into_one_destination_never_lose_a_shot() {
    for trial in 0..CONCURRENT_SESSION_TRIALS {
        let root = TempDir::new().unwrap();
        let jpeg_only = root.path().join("A");
        write_file(
            &jpeg_only.join("DCIM/100NCZ_6/DSC_0001.JPG"),
            b"jpeg from A",
        );
        let raw_and_jpeg = root.path().join("B");
        write_file(
            &raw_and_jpeg.join("DCIM/100NCZ_6/DSC_0001.NEF"),
            b"raw from B",
        );
        write_file(
            &raw_and_jpeg.join("DCIM/100NCZ_6/DSC_0001.JPG"),
            b"jpeg from B",
        );
        let start_together = Barrier::new(2);
        ingest(plan_in(root.path()), Vec::new());

        let runs: Vec<Run> = thread::scope(|scope| {
            let sessions: Vec<_> = [&jpeg_only, &raw_and_jpeg]
                .into_iter()
                .map(|card| {
                    let start_together = &start_together;
                    let plan = plan_in(root.path());
                    scope.spawn(move || ingest_in_its_own_session(plan, open(card), start_together))
                })
                .collect();
            sessions
                .into_iter()
                .map(|run| run.join().unwrap())
                .collect()
        });

        let failed: u32 = runs.iter().map(|run| run.totals().2).sum();
        let destination = files_below(&root.path().join("destination"));
        let contents = sorted_contents(&destination);
        for expected in [&b"jpeg from A"[..], b"raw from B", b"jpeg from B"] {
            assert!(
                contents.iter().any(|content| content == expected),
                "trial {trial}: {} is missing from {:?}",
                String::from_utf8_lossy(expected),
                destination.keys().collect::<Vec<_>>()
            );
        }
        assert_eq!(failed, 0, "trial {trial}");
        assert_eq!(destination, files_below(&root.path().join("backup")));
        assert!(destination.keys().all(|name| !name.ends_with(".part")));
    }
}

fn jpeg_stating(stars: Option<i8>) -> Vec<u8> {
    let Some(stars) = stars else {
        return vec![0xFF, 0xD8, 0xFF, 0xD9];
    };
    let payload = format!("http://ns.adobe.com/xap/1.0/\0<xmp:Rating>{stars}</xmp:Rating>");
    let segment_length = u16::try_from(payload.len() + 2).unwrap().to_be_bytes();
    [
        &[0xFF, 0xD8, 0xFF, 0xE1],
        &segment_length[..],
        payload.as_bytes(),
        &[0xFF, 0xD9],
    ]
    .concat()
}

// A TIFF header and one IFD whose only entry is the XMP packet, tag 0x02BC.
fn raw_stating(stars: i8) -> Vec<u8> {
    const PACKET_POSITION: u32 = 26;
    let packet = format!("<xmp:Rating>{stars}</xmp:Rating>");
    [
        &b"II*\0\x08\0\0\0\x01\0\xBC\x02\x01\0"[..],
        &(packet.len() as u32).to_le_bytes(),
        &PACKET_POSITION.to_le_bytes(),
        &[0; 4],
        packet.as_bytes(),
    ]
    .concat()
}

#[test]
fn rated_only_copies_the_shots_the_survey_counted_and_never_one_it_cannot_tell() {
    let card_root = TempDir::new().unwrap();
    let card = card_root.path().join("card");
    for (name, content) in [
        ("DSC_0000.NEF", raw_stating(0)),
        ("DSC_0001.NEF", raw_stating(3)),
        ("DSC_0001.JPG", jpeg_stating(None)),
        ("DSC_0001.WAV", b"memo".to_vec()),
        ("DSC_0001.XMP", b"sidecar".to_vec()),
        ("DSC_0002.NEF", raw_stating(0)),
        ("DSC_0002.JPG", jpeg_stating(Some(0))),
        ("DSC_0003.NEF", raw_stating(0)),
        ("DSC_0003.JPG", jpeg_stating(Some(5))),
        ("DSC_0004.NEF", raw_stating(0)),
        ("DSC_0004.JPG", jpeg_stating(None)),
        ("DSC_0005.NEF", b"damaged".to_vec()),
        ("DSC_0006.JPG", jpeg_stating(None)),
        ("DSC_0007.HEIC", b"a format not read".to_vec()),
        ("DSC_0008.MOV", b"clip".to_vec()),
        ("DSC_0009.JPG", jpeg_stating(Some(4))),
        ("DSC_0010.NEF", raw_stating(-1)),
        ("DSC_0011.JPG", jpeg_stating(Some(-1))),
    ] {
        write_file(&card.join("DCIM/100").join(name), &content);
    }
    let filters = photorig_ingest::IngestFilters {
        rated_only: true,
        ..photorig_ingest::IngestFilters::default()
    };
    let without_ratings = survey_card(
        &open(&card),
        None,
        &photorig_ingest::IngestFilters::default(),
    )
    .unwrap();
    assert!(!without_ratings.covers(&filters));
    let survey = survey_card(&open(&card), None, &filters).unwrap();
    let run_root = TempDir::new().unwrap();
    let plan = IngestPlan {
        filters,
        ..IngestPlan::new(
            run_root.path().join("destination"),
            run_root.path().join("ledger.sqlite"),
        )
    };
    let first_landing =
        survey
            .first_file(&filters)
            .unwrap()
            .destination_in(&plan.layout, None, &plan.destination);

    let run = ingest(plan, vec![open(&card)]);

    let destination = files_below(&run_root.path().join("destination"));
    assert_eq!(
        destination.keys().collect::<Vec<_>>(),
        [
            "DSC_0001.JPG",
            "DSC_0001.NEF",
            "DSC_0001.WAV",
            "DSC_0001.XMP",
            "DSC_0003.JPG",
            "DSC_0003.NEF",
            "DSC_0005.NEF",
            "DSC_0006.JPG",
            "DSC_0007.HEIC",
            "DSC_0009.JPG",
        ]
    );
    assert!(first_landing.ends_with("DSC_0001.NEF"));
    let selection = survey.selection(&filters);
    assert_eq!(selection.count.kept, run.totals().0);
    assert_eq!(selection.count.total, 18);
    let rated_jpeg = run
        .records()
        .into_iter()
        .find(|record| record.path.ends_with("DSC_0009.JPG"));
    assert_eq!(rated_jpeg.map(|record| record.rating.stars()), Some(4));
}
