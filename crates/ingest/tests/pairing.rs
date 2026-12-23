use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

use photorig_core::{ImageRecord, IngestEvent};
use photorig_ingest::{Card, IngestPlan, IngestSession, Layout, MetadataOutput, MetadataWriter};
use tempfile::TempDir;

const RAW: &str = "DCIM/100CANON/IMG_0001.CR3";
const JPEG: &str = "DCIM/100CANON/IMG_0001.JPG";

#[derive(Clone, Copy)]
struct Shot {
    serial: Option<&'static str>,
    taken: &'static str,
    fraction: Option<&'static str>,
    iso: u16,
}

const SHOT: Shot = Shot {
    serial: Some("161402002255"),
    taken: "2026:09:24 17:00:50",
    fraction: Some("07"),
    iso: 100,
};

enum Field {
    Text(String),
    Short(u16),
    Ratio(u32, u32),
}

// TIFF 6.0: a header, then directories of 12-byte entries whose longer values lie behind them.
fn tiff(main: &[(u16, Field)], exif: &[(u16, Field)]) -> Vec<u8> {
    const HEADER: &[u8] = b"II*\0\x08\0\0\0";
    const EXIF_POINTER: u16 = 0x8769;
    let directory_bytes = |entries: usize| 2 + 12 * entries + 4;
    let exif_start = HEADER.len() + directory_bytes(main.len() + 1);
    let mut values_start = exif_start + directory_bytes(exif.len());
    let mut values = Vec::new();
    let mut directory = |fields: &[(u16, Field)], exif_at: Option<usize>| {
        let count = fields.len() + usize::from(exif_at.is_some());
        let mut bytes = (count as u16).to_le_bytes().to_vec();
        let mut entry = |tag: u16, kind: u16, count: usize, value: Vec<u8>| {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend((count as u32).to_le_bytes());
            if value.len() <= 4 {
                bytes.extend(&value);
                bytes.extend(vec![0; 4 - value.len()]);
            } else {
                bytes.extend((values_start as u32).to_le_bytes());
                values_start += value.len();
                values.extend(value);
            }
        };
        for (tag, field) in fields {
            match field {
                Field::Text(text) => {
                    let value = [text.as_bytes(), &[0]].concat();
                    entry(*tag, 2, value.len(), value);
                }
                Field::Short(number) => entry(*tag, 3, 1, number.to_le_bytes().to_vec()),
                Field::Ratio(above, below) => {
                    let value = [above.to_le_bytes(), below.to_le_bytes()].concat();
                    entry(*tag, 5, 1, value);
                }
            }
        }
        if let Some(position) = exif_at {
            entry(EXIF_POINTER, 4, 1, (position as u32).to_le_bytes().to_vec());
        }
        bytes.extend([0; 4]);
        bytes
    };
    let main = directory(main, Some(exif_start));
    let exif = directory(exif, None);
    [HEADER, &main, &exif, &values].concat()
}

fn exif_of(shot: Shot) -> Vec<u8> {
    let main = [
        (0x010F, Field::Text("Canon".to_owned())),
        (0x0110, Field::Text("Canon EOS R6 Mark III".to_owned())),
    ];
    let mut exif = vec![
        (0x829A, Field::Ratio(1, 500)),
        (0x8827, Field::Short(shot.iso)),
        (0x9003, Field::Text(shot.taken.to_owned())),
    ];
    if let Some(fraction) = shot.fraction {
        exif.push((0x9291, Field::Text(fraction.to_owned())));
    }
    if let Some(serial) = shot.serial {
        exif.push((0xA431, Field::Text(serial.to_owned())));
    }
    tiff(&main, &exif)
}

fn raw_of(shot: Shot) -> Vec<u8> {
    [exif_of(shot), b"raw sensor data".to_vec()].concat()
}

fn jpeg_of(shot: Shot) -> Vec<u8> {
    let payload = [b"Exif\0\0".to_vec(), exif_of(shot)].concat();
    let length = u16::try_from(payload.len() + 2).unwrap().to_be_bytes();
    [
        &[0xFF, 0xD8, 0xFF, 0xE1],
        &length[..],
        &payload,
        &[0xFF, 0xD9],
    ]
    .concat()
}

struct Desk {
    root: TempDir,
}

impl Desk {
    fn new() -> Self {
        Self {
            root: TempDir::new().unwrap(),
        }
    }

    fn put(&self, relative_path: &str, content: &[u8]) {
        let path = self.root.path().join(relative_path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn card_with(&self, name: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
        for (relative_path, content) in files {
            self.put(&format!("{name}/{relative_path}"), content);
        }
        self.root.path().join(name)
    }

    fn raw_card(&self, shot: Shot) -> PathBuf {
        self.card_with("raws", &[(RAW, raw_of(shot))])
    }

    fn jpeg_card(&self, shot: Shot) -> PathBuf {
        self.card_with("jpegs", &[(JPEG, jpeg_of(shot))])
    }

    fn plan(&self) -> IngestPlan {
        IngestPlan {
            backup: Some(self.root.path().join("backup")),
            layout: Layout::new("", "{filename}").unwrap(),
            verify: true,
            ..IngestPlan::new(
                self.root.path().join("destination"),
                self.root.path().join("ledger.sqlite"),
            )
        }
    }

    fn files_in(&self, folder: &str) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(self.root.path().join(folder))
            .into_iter()
            .flatten()
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, fs::read(entry.path()).unwrap())
            })
            .collect()
    }

    fn names_in(&self, folder: &str) -> Vec<String> {
        self.files_in(folder).into_keys().collect()
    }
}

struct Run {
    records: Vec<ImageRecord>,
    copied: u32,
    failed: u32,
}

fn ingest(plan: IngestPlan, cards: &[&Path]) -> Run {
    let (sender, receiver) = mpsc::sync_channel(0);
    let collector = thread::spawn(move || receiver.into_iter().collect::<Vec<IngestEvent>>());
    let mut session = IngestSession::start(plan, sender).unwrap();
    let cards = cards.iter().map(|card| Card::open(card).unwrap()).collect();
    assert!(session.add_cards(cards).is_empty());
    let summaries = session.finish();
    let records = collector
        .join()
        .unwrap()
        .into_iter()
        .filter_map(|event| match event {
            IngestEvent::FileCopied { record, .. } => Some(record),
            _ => None,
        })
        .collect();
    Run {
        records,
        copied: summaries.iter().map(|summary| summary.counts.copied).sum(),
        failed: summaries.iter().map(|summary| summary.counts.failed).sum(),
    }
}

// What a template does: the raw gets a sidecar, the JPEG is written anew with the caption in it.
fn captioning() -> MetadataWriter {
    Box::new(|file| {
        Ok(match file.destination.extension().unwrap().to_str() {
            Some("JPG") => {
                MetadataOutput::RewrittenFile([file.bytes, b"caption".as_slice()].concat())
            }
            _ => MetadataOutput::Sidecar(b"<caption/>".to_vec()),
        })
    })
}

fn assert_one_picture(records: &[ImageRecord], stem: &str) {
    let joined = records.last().unwrap();
    assert!(joined.path.ends_with(format!("{stem}.CR3")), "{joined:?}");
    let companion = joined.companion.as_ref().unwrap();
    assert!(companion.ends_with(format!("{stem}.JPG")), "{joined:?}");
}

#[test]
fn the_second_half_takes_the_first_halfs_name_in_either_order_and_neither_is_copied_again() {
    for raw_goes_first in [true, false] {
        for template in [false, true] {
            let desk = Desk::new();
            let (raws, jpegs) = (desk.raw_card(SHOT), desk.jpeg_card(SHOT));
            let cards = match raw_goes_first {
                true => [&raws, &jpegs],
                false => [&jpegs, &raws],
            };
            let plan = || IngestPlan {
                metadata: template.then(captioning),
                ..desk.plan()
            };
            ingest(plan(), &[cards[0]]);

            let second = ingest(plan(), &[cards[1]]);

            let expected: &[&str] = match template {
                true => &["IMG_0001.CR3", "IMG_0001.JPG", "IMG_0001.xmp"],
                false => &["IMG_0001.CR3", "IMG_0001.JPG"],
            };
            assert_eq!(desk.names_in("destination"), expected);
            assert_eq!(desk.files_in("backup"), desk.files_in("destination"));
            assert_eq!(desk.files_in("destination")["IMG_0001.CR3"], raw_of(SHOT));
            assert_one_picture(&second.records, "IMG_0001");
            let before = desk.files_in("destination");
            let again = ingest(plan(), &[&raws, &jpegs]);
            assert_eq!(
                (again.copied, again.failed),
                (0, 0),
                "{raw_goes_first} {template}"
            );
            assert_eq!(desk.files_in("destination"), before);
        }
    }
}

#[test]
fn both_cards_at_once_end_under_one_name_for_every_shot() {
    let desk = Desk::new();
    let shots: Vec<(String, Shot)> = (0..24)
        .map(|number| {
            let fraction: &'static str = Box::leak(format!("{number:02}").into_boxed_str());
            let shot = Shot {
                fraction: Some(fraction),
                ..SHOT
            };
            (format!("IMG_{number:04}"), shot)
        })
        .collect();
    for (stem, shot) in &shots {
        desk.put(&format!("raws/DCIM/100CANON/{stem}.CR3"), &raw_of(*shot));
        desk.put(&format!("jpegs/DCIM/100CANON/{stem}.JPG"), &jpeg_of(*shot));
    }
    let root = desk.root.path();

    let run = ingest(desk.plan(), &[&root.join("raws"), &root.join("jpegs")]);

    let expected: Vec<String> = shots
        .iter()
        .flat_map(|(stem, _)| [format!("{stem}.CR3"), format!("{stem}.JPG")])
        .collect();
    assert_eq!(desk.names_in("destination"), expected);
    assert_eq!(desk.names_in("backup"), expected);
    assert_eq!((run.copied, run.failed), (48, 0));
}

#[test]
fn a_file_of_the_same_name_that_is_not_proven_to_be_the_other_half_keeps_its_own_name() {
    let strangers = [
        (
            "another body",
            Shot {
                serial: Some("9"),
                ..SHOT
            },
        ),
        (
            "another second",
            Shot {
                taken: "2026:09:24 17:00:51",
                ..SHOT
            },
        ),
        (
            "another fraction",
            Shot {
                fraction: Some("08"),
                ..SHOT
            },
        ),
        (
            "no fraction on one side",
            Shot {
                fraction: None,
                ..SHOT
            },
        ),
        (
            "no serial on one side",
            Shot {
                serial: None,
                ..SHOT
            },
        ),
    ];
    for (case, stranger) in strangers {
        let desk = Desk::new();
        let (raws, jpegs) = (desk.raw_card(SHOT), desk.jpeg_card(stranger));
        ingest(desk.plan(), &[&raws]);

        ingest(desk.plan(), &[&jpegs]);

        assert_eq!(
            desk.names_in("destination"),
            ["IMG_0001.CR3", "IMG_0001_1.JPG"],
            "{case}"
        );
        assert_eq!(desk.files_in("destination")["IMG_0001.CR3"], raw_of(SHOT));
        let again = ingest(desk.plan(), &[&raws, &jpegs]);
        assert_eq!((again.copied, again.failed), (0, 0), "{case}");
    }
}

#[test]
fn without_a_serial_the_two_halves_must_also_be_exposed_alike() {
    let unnumbered = Shot {
        serial: None,
        fraction: None,
        ..SHOT
    };
    let cases = [
        (unnumbered, "IMG_0001.JPG"),
        (
            Shot {
                iso: 200,
                ..unnumbered
            },
            "IMG_0001_1.JPG",
        ),
    ];
    for (second, expected) in cases {
        let desk = Desk::new();
        ingest(desk.plan(), &[&desk.raw_card(unnumbered)]);

        ingest(desk.plan(), &[&desk.jpeg_card(second)]);

        assert_eq!(desk.names_in("destination"), ["IMG_0001.CR3", expected]);
    }
}

#[test]
fn a_template_with_numbers_gives_the_second_half_the_first_ones_number() {
    let desk = Desk::new();
    let plan = || IngestPlan {
        layout: Layout::new("", "{filename}-{seq}").unwrap(),
        ..desk.plan()
    };
    ingest(plan(), &[&desk.raw_card(SHOT)]);

    let second = ingest(plan(), &[&desk.jpeg_card(SHOT)]);

    assert_eq!(
        desk.names_in("destination"),
        ["IMG_0001-0001.CR3", "IMG_0001-0001.JPG"]
    );
    assert_one_picture(&second.records, "IMG_0001-0001");
}

#[test]
fn a_backup_holding_something_else_in_the_free_place_stops_the_pairing_and_keeps_it() {
    for stranger in ["IMG_0001.JPG", "IMG_0001.jpeg"] {
        let desk = Desk::new();
        ingest(desk.plan(), &[&desk.raw_card(SHOT)]);
        desk.put(&format!("backup/{stranger}"), b"someone else's");

        ingest(desk.plan(), &[&desk.jpeg_card(SHOT)]);

        assert_eq!(desk.files_in("backup")[stranger], b"someone else's");
        assert_eq!(
            desk.names_in("destination"),
            ["IMG_0001.CR3", "IMG_0001_1.JPG"],
            "{stranger}"
        );
    }
}

#[test]
fn a_backup_holding_another_raw_under_the_name_stops_the_pairing() {
    let desk = Desk::new();
    ingest(desk.plan(), &[&desk.raw_card(SHOT)]);
    let other = raw_of(Shot {
        serial: Some("9"),
        ..SHOT
    });
    desk.put("backup/IMG_0001.CR3", &other);

    ingest(desk.plan(), &[&desk.jpeg_card(SHOT)]);

    assert_eq!(desk.files_in("backup")["IMG_0001.CR3"], other);
    assert_eq!(
        desk.names_in("destination"),
        ["IMG_0001.CR3", "IMG_0001_1.JPG"]
    );
}

#[test]
fn a_backup_chosen_for_the_second_card_alone_gets_that_cards_file() {
    let desk = Desk::new();
    let without_backup = IngestPlan {
        backup: None,
        ..desk.plan()
    };
    ingest(without_backup, &[&desk.raw_card(SHOT)]);

    ingest(desk.plan(), &[&desk.jpeg_card(SHOT)]);

    assert_eq!(desk.names_in("backup"), ["IMG_0001.JPG"]);
    assert_eq!(
        desk.names_in("destination"),
        ["IMG_0001.CR3", "IMG_0001.JPG"]
    );
}

#[test]
fn a_first_half_deleted_or_renamed_meanwhile_leaves_the_second_as_its_own_photo() {
    // A backup still holds the raw under its name, so the JPEG steps aside there as before.
    for (has_backup, expected) in [(false, "IMG_0001.JPG"), (true, "IMG_0001_1.JPG")] {
        for renamed_to in [None, Some("final.CR3")] {
            let desk = Desk::new();
            let plan = || IngestPlan {
                backup: has_backup.then(|| desk.root.path().join("backup")),
                ..desk.plan()
            };
            ingest(plan(), &[&desk.raw_card(SHOT)]);
            let raw = desk.root.path().join("destination/IMG_0001.CR3");
            match renamed_to {
                Some(name) => fs::rename(&raw, raw.with_file_name(name)).unwrap(),
                None => fs::remove_file(&raw).unwrap(),
            }

            let second = ingest(plan(), &[&desk.jpeg_card(SHOT)]);

            assert!(second.records[0].path.ends_with(expected));
            assert_eq!(second.records[0].companion, None);
        }
    }
}

#[test]
fn a_half_copied_by_a_run_that_recorded_nothing_is_taken_over_instead_of_duplicated() {
    let desk = Desk::new();
    ingest(desk.plan(), &[&desk.raw_card(SHOT)]);
    desk.put("destination/IMG_0001.JPG", &jpeg_of(SHOT));

    let second = ingest(desk.plan(), &[&desk.jpeg_card(SHOT)]);

    assert_eq!(
        desk.names_in("destination"),
        ["IMG_0001.CR3", "IMG_0001.JPG"]
    );
    assert_eq!(desk.names_in("backup"), desk.names_in("destination"));
    assert_one_picture(&second.records, "IMG_0001");
}

#[test]
fn a_second_copy_of_a_half_that_is_there_already_lands_as_it_did_before() {
    let desk = Desk::new();
    let (raws, jpegs) = (desk.raw_card(SHOT), desk.jpeg_card(SHOT));
    let spare = desk.card_with("spare", &[(RAW, raw_of(SHOT))]);
    ingest(desk.plan(), &[&raws, &jpegs]);

    ingest(desk.plan(), &[&spare]);

    assert_eq!(
        desk.names_in("destination"),
        ["IMG_0001.CR3", "IMG_0001.JPG", "IMG_0001_1.CR3"]
    );
    let again = ingest(desk.plan(), &[&raws, &jpegs, &spare]);
    assert_eq!((again.copied, again.failed), (0, 0));
}

#[test]
fn different_voice_memos_on_the_two_cards_keep_the_files_apart() {
    let desk = Desk::new();
    let memo = "DCIM/100CANON/IMG_0001.WAV";
    let raws = desk.card_with("raws", &[(RAW, raw_of(SHOT)), (memo, b"one".to_vec())]);
    let jpegs = desk.card_with("jpegs", &[(JPEG, jpeg_of(SHOT)), (memo, b"other".to_vec())]);
    ingest(desk.plan(), &[&raws]);

    ingest(desk.plan(), &[&jpegs]);

    let files = desk.files_in("destination");
    assert_eq!(files["IMG_0001.WAV"], b"one");
    assert_eq!(files["IMG_0001_1.WAV"], b"other");
    assert_eq!(files["IMG_0001_1.JPG"], jpeg_of(SHOT));
}

#[test]
fn the_same_voice_memo_on_both_cards_is_kept_once() {
    let desk = Desk::new();
    let memo = "DCIM/100CANON/IMG_0001.WAV";
    let raws = desk.card_with("raws", &[(RAW, raw_of(SHOT)), (memo, b"one".to_vec())]);
    let jpegs = desk.card_with("jpegs", &[(JPEG, jpeg_of(SHOT)), (memo, b"one".to_vec())]);
    ingest(desk.plan(), &[&raws]);

    let second = ingest(desk.plan(), &[&jpegs]);

    assert_eq!(
        desk.names_in("destination"),
        ["IMG_0001.CR3", "IMG_0001.JPG", "IMG_0001.WAV"]
    );
    assert!(second.records[0].voice_memo.is_some());
    let again = ingest(desk.plan(), &[&raws, &jpegs]);
    assert_eq!((again.copied, again.failed), (0, 0));
}

#[cfg(unix)]
#[test]
fn a_join_that_cannot_be_written_leaves_the_first_half_alone_and_joins_on_the_next_run() {
    use std::os::unix::fs::PermissionsExt;

    let desk = Desk::new();
    let (raws, jpegs) = (desk.raw_card(SHOT), desk.jpeg_card(SHOT));
    ingest(desk.plan(), &[&raws]);
    let backup = desk.root.path().join("backup");
    let writable = |mode| fs::set_permissions(&backup, fs::Permissions::from_mode(mode)).unwrap();
    writable(0o555);

    let failed = ingest(desk.plan(), &[&jpegs]);

    writable(0o755);
    assert_eq!((failed.copied, failed.failed), (0, 1));
    assert_eq!(desk.names_in("destination"), ["IMG_0001.CR3"]);
    assert_eq!(desk.files_in("destination")["IMG_0001.CR3"], raw_of(SHOT));
    assert_eq!(desk.names_in("backup"), ["IMG_0001.CR3"]);
    let retried = ingest(desk.plan(), &[&jpegs]);
    assert_one_picture(&retried.records, "IMG_0001");
    let again = ingest(desk.plan(), &[&raws, &jpegs]);
    assert_eq!((again.copied, again.failed), (0, 0));
}

#[test]
fn a_half_that_cannot_be_noted_down_records_nothing_and_is_adopted_and_paired_next_time() {
    let desk = Desk::new();
    let other = desk.card_with("other", &[("DCIM/100CANON/IMG_0002.CR3", raw_of(SHOT))]);
    ingest(desk.plan(), &[&other]);
    let ledger = rusqlite::Connection::open(desk.root.path().join("ledger.sqlite")).unwrap();
    ledger
        .execute_batch(
            "CREATE TRIGGER no_shots BEFORE INSERT ON shots
             BEGIN SELECT RAISE(ABORT, 'no room'); END;",
        )
        .unwrap();
    let (raws, jpegs) = (desk.raw_card(SHOT), desk.jpeg_card(SHOT));

    let failed = ingest(desk.plan(), &[&raws]);

    assert_eq!((failed.copied, failed.failed), (0, 1));
    let recorded: u32 = ledger
        .query_row(
            "SELECT COUNT(*) FROM files
             WHERE relative_path LIKE '%IMG_0001%' AND destination_stem IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(recorded, 0);
    ledger.execute_batch("DROP TRIGGER no_shots;").unwrap();
    ingest(desk.plan(), &[&raws]);
    let joined = ingest(desk.plan(), &[&jpegs]);
    assert_one_picture(&joined.records, "IMG_0001");
    assert_eq!(
        desk.names_in("destination"),
        ["IMG_0001.CR3", "IMG_0001.JPG", "IMG_0002.CR3"]
    );
}
