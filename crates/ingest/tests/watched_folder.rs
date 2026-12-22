use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use photorig_core::IngestEvent;
use photorig_ingest::{
    Card, CardSummary, FileBatch, FolderEvent, FolderPoll, IngestError, IngestPlan, IngestSession,
    Layout, WatchPace,
};
use tempfile::TempDir;

struct Watched {
    root: TempDir,
    card: Card,
    folder: FolderPoll,
}

impl Watched {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        fs::create_dir(root.path().join("incoming")).unwrap();
        let card = Card::open(&root.path().join("incoming")).unwrap();
        let at_once = WatchPace {
            steady_for: Duration::ZERO,
            ..WatchPace::default()
        };
        let folder = FolderPoll::new(&card, at_once);
        Self { root, card, folder }
    }

    fn receive(&self, name: &str, content: Vec<u8>) {
        fs::write(self.root.path().join("incoming").join(name), content).unwrap();
    }

    fn finished_files(&mut self) -> FileBatch {
        let events = self.folder.poll(Instant::now());
        let batch = events.into_iter().find_map(|event| match event {
            FolderEvent::Ready(batch) => Some(batch),
            _ => None,
        });
        batch.expect("files are finished")
    }

    fn plan(&self) -> IngestPlan {
        IngestPlan {
            layout: Layout::new("", "{seq}_{filename}").unwrap(),
            ..IngestPlan::new(
                self.root.path().join("destination"),
                self.root.path().join("ledger.sqlite"),
            )
        }
    }

    fn ingest_finished_files(&mut self) -> CardSummary {
        let batch = self.finished_files();
        let (sender, events) = mpsc::sync_channel::<IngestEvent>(0);
        let collector = thread::spawn(move || events.into_iter().count());
        let mut session = IngestSession::start(self.plan(), sender).unwrap();
        assert!(session.add_batch(self.card.clone(), batch).is_none());
        let summary = session.finish().remove(0);
        collector.join().unwrap();
        summary
    }

    fn destination(&self) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(self.root.path().join("destination"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, fs::read(entry.path()).unwrap())
            })
            .collect()
    }

    fn destination_names(&self) -> Vec<String> {
        self.destination().into_keys().collect()
    }
}

// A TIFF with an empty first directory: all a raw file needs to be whole.
fn raw(content: &str) -> Vec<u8> {
    [&b"II*\0\x08\0\0\0\0\0\0\0\0\0"[..], content.as_bytes()].concat()
}

fn jpeg(content: &str) -> Vec<u8> {
    [
        &[0xFF, 0xD8, 0xFF, 0xDA, 0, 2][..],
        content.as_bytes(),
        &[0xFF, 0xD9],
    ]
    .concat()
}

#[test]
fn the_second_half_of_a_pair_takes_the_name_and_number_of_the_first() {
    for (first, second) in [("a.NEF", "a.JPG"), ("a.JPG", "a.NEF")] {
        let mut watched = Watched::new();
        let content = |name: &str| match name.ends_with("NEF") {
            true => raw(name),
            false => jpeg(name),
        };
        watched.receive(first, content(first));
        watched.ingest_finished_files();
        watched.receive(second, content(second));

        let summary = watched.ingest_finished_files();

        assert_eq!((summary.counts.copied, summary.counts.failed), (1, 0));
        assert_eq!(
            watched.destination_names(),
            ["0001_a.JPG", "0001_a.NEF"],
            "{first} then {second}"
        );
    }
}

#[test]
fn a_photo_removed_from_the_destination_stays_removed_when_its_other_half_arrives() {
    let mut watched = Watched::new();
    watched.receive("a.NEF", raw("a"));
    watched.ingest_finished_files();
    fs::remove_file(watched.root.path().join("destination/0001_a.NEF")).unwrap();
    watched.receive("a.JPG", jpeg("a"));

    watched.ingest_finished_files();

    assert_eq!(watched.destination_names(), ["0001_a.JPG"]);
}

#[test]
fn a_file_that_changes_after_it_was_taken_lands_beside_the_first() {
    let mut watched = Watched::new();
    watched.receive("a.NEF", raw("first"));
    watched.ingest_finished_files();
    watched.receive("a.NEF", raw("second, longer"));

    watched.ingest_finished_files();

    let contents: Vec<Vec<u8>> = watched.destination().into_values().collect();
    assert_eq!(contents, [raw("first"), raw("second, longer")]);
}

#[test]
fn a_destination_in_the_watched_folder_is_refused() {
    let mut watched = Watched::new();
    watched.receive("a.NEF", raw("a"));
    let batch = watched.finished_files();
    let plan = IngestPlan {
        destination: watched.root.path().join("incoming/sorted"),
        ..watched.plan()
    };
    let (sender, _events) = mpsc::sync_channel(1);
    let mut session = IngestSession::start(plan, sender).unwrap();

    let rejected = session.add_batch(watched.card.clone(), batch).unwrap();

    assert!(matches!(rejected.reason, IngestError::WatchOverlaps { .. }));
    assert!(!Path::new(&watched.root.path().join("incoming/sorted")).exists());
}
