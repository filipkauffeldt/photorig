use std::collections::BTreeMap;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use photorig_core::{CardId, IngestEvent};
use sysinfo::{DiskRefreshKind, Disks};

use crate::camera_folders::camera_folders;
use crate::{Card, IngestError};

#[derive(Debug, Clone)]
pub(crate) struct MountedVolume {
    pub(crate) mount_point: PathBuf,
    pub(crate) filesystem_uuid: Option<String>,
    pub(crate) volume_label: Option<String>,
    pub(crate) file_system: String,
    pub(crate) capacity: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeFacts {
    pub file_system: String,
    pub capacity: u64,
}

pub fn volume_facts_at(mount_point: &Path) -> Option<VolumeFacts> {
    mounted_volumes()
        .ok()?
        .into_iter()
        .find(|volume| volume.mount_point == mount_point)
        .map(|volume| VolumeFacts {
            file_system: volume.file_system,
            capacity: volume.capacity,
        })
}

pub(crate) fn mounted_volumes() -> Result<Vec<MountedVolume>, IngestError> {
    let disks = Disks::new_with_refreshed_list_specifics(DiskRefreshKind::nothing().with_storage())
        .map_err(|failure| IngestError::ListVolumes(failure.to_string()))?;
    let volumes = disks
        .iter()
        .map(|disk| MountedVolume {
            mount_point: disk.mount_point().to_owned(),
            filesystem_uuid: filesystem_uuid(Path::new(disk.name())),
            volume_label: volume_label_of(disk.name()),
            file_system: disk.file_system().to_string_lossy().into_owned(),
            capacity: disk.total_space(),
        })
        .collect();
    Ok(volumes)
}

pub fn detect_cards() -> Result<Vec<Card>, IngestError> {
    let cards = mounted_volumes()?
        .iter()
        .filter(|volume| looks_like_a_camera_card(&volume.mount_point))
        .map(Card::from_volume)
        .collect();
    Ok(cards)
}

#[derive(Debug)]
pub struct CardWatcher {
    stop_signal: Option<Sender<()>>,
    poller: Option<JoinHandle<()>>,
}

impl Drop for CardWatcher {
    fn drop(&mut self) {
        drop(self.stop_signal.take());
        if let Some(poller) = self.poller.take() {
            poller.join().expect("the card poller never panics");
        }
    }
}

pub fn watch_cards(poll_interval: Duration, events: SyncSender<IngestEvent>) -> CardWatcher {
    let (stop_signal, stopped) = mpsc::channel::<()>();
    let poller = thread::spawn(move || {
        let mut known_cards = BTreeMap::new();
        loop {
            // A poll that panics is skipped like one that fails.
            let polled = catch_unwind(|| detect_cards().map(cards_by_id));
            if let Ok(Ok(present_cards)) = polled {
                for event in changes_between(&known_cards, &present_cards) {
                    if events.send(event).is_err() {
                        return;
                    }
                }
                known_cards = present_cards;
            }
            if stopped.recv_timeout(poll_interval) != Err(RecvTimeoutError::Timeout) {
                return;
            }
        }
    });
    CardWatcher {
        stop_signal: Some(stop_signal),
        poller: Some(poller),
    }
}

fn looks_like_a_camera_card(mount_point: &Path) -> bool {
    // An error comes from listing a camera folder that is there, and the ingest will report it.
    mount_point != Path::new("/")
        && !matches!(camera_folders(mount_point), Ok(folders) if folders.is_empty())
}

fn cards_by_id(cards: Vec<Card>) -> BTreeMap<CardId, Card> {
    cards.into_iter().map(|card| (card.id(), card)).collect()
}

fn changes_between(
    known_cards: &BTreeMap<CardId, Card>,
    present_cards: &BTreeMap<CardId, Card>,
) -> Vec<IngestEvent> {
    let removed = known_cards
        .keys()
        .filter(|id| !present_cards.contains_key(id))
        .map(|&card| IngestEvent::CardRemoved { card });
    let detected = present_cards
        .values()
        .filter(|card| !known_cards.contains_key(&card.id()))
        .map(|card| IngestEvent::CardDetected {
            card: card.id(),
            label: card.label().to_owned(),
            mount: card.root().to_owned(),
        });
    removed.chain(detected).collect()
}

#[cfg(windows)]
fn volume_label_of(disk_name: &std::ffi::OsStr) -> Option<String> {
    let label = disk_name.to_string_lossy().trim().to_owned();
    (!label.is_empty()).then_some(label)
}

#[cfg(not(windows))]
fn volume_label_of(_disk_name: &std::ffi::OsStr) -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
fn filesystem_uuid(device: &Path) -> Option<String> {
    let device = std::fs::canonicalize(device).ok()?;
    std::fs::read_dir("/dev/disk/by-uuid")
        .ok()?
        .flatten()
        .find(|link| std::fs::canonicalize(link.path()).is_ok_and(|target| target == device))
        .map(|link| link.file_name().to_string_lossy().into_owned())
}

#[cfg(not(target_os = "linux"))]
fn filesystem_uuid(_device: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card_on(mount_point: &str) -> Card {
        Card::from_volume(&MountedVolume {
            mount_point: PathBuf::from(mount_point),
            filesystem_uuid: None,
            volume_label: None,
            file_system: "exfat".to_owned(),
            capacity: 64_000_000_000,
        })
    }

    #[test]
    fn reports_inserted_and_removed_cards_once() {
        let first = card_on("/media/someone/FIRST");
        let second = card_on("/media/someone/SECOND");
        let known = cards_by_id(vec![first.clone()]);
        let present = cards_by_id(vec![second.clone()]);

        let changes = changes_between(&known, &present);

        assert_eq!(
            changes,
            [
                IngestEvent::CardRemoved { card: first.id() },
                IngestEvent::CardDetected {
                    card: second.id(),
                    label: "SECOND".to_owned(),
                    mount: PathBuf::from("/media/someone/SECOND"),
                },
            ]
        );
        assert!(changes_between(&present, &present).is_empty());
    }

    #[test]
    fn a_reinserted_card_keeps_its_id() {
        assert_eq!(card_on("/media/a/CARD").id(), card_on("/media/a/CARD").id());
    }

    #[test]
    fn only_volumes_with_a_folder_cameras_record_into_are_cards() {
        let folders = [
            ("DCIM", true),
            ("PRIVATE/M4ROOT/CLIP", true),
            ("XFVC/REEL_0001", true),
            ("CRM/REEL_0001", true),
            ("PRIVATE/M4ROOT", false),
            ("CRM", false),
            ("Documents", false),
        ];

        for (folder, is_a_card) in folders {
            let volume = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(volume.path().join(folder)).unwrap();

            assert_eq!(
                looks_like_a_camera_card(volume.path()),
                is_a_card,
                "{folder}"
            );
        }
    }
}
