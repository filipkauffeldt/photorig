use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use rune::{Tx, Waker};

use super::State;
use super::refresh::{RescannedPhoto, inspect};
use super::session_readings::KnownReadings;
use crate::error::AppError;
use crate::inbox::Inbox;
use crate::library::Item;

struct PhotosToCheck {
    items: Arc<[Item]>,
    sizes_by_index: Vec<(usize, u64)>,
    read_at: SystemTime,
    checked_since: SystemTime,
}

struct ChangesFound {
    check: u64,
    checked_since: SystemTime,
    changed: Vec<(usize, RescannedPhoto)>,
}

#[derive(Default)]
pub(crate) struct AwayCheck {
    inbox: Inbox<ChangesFound>,
    latest: Arc<AtomicU64>,
}

impl AwayCheck {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    pub(super) fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }

    fn is_latest(&self, check: u64) -> bool {
        self.latest.load(Ordering::Relaxed) == check
    }

    fn start(&self, photos: PhotosToCheck) -> std::io::Result<()> {
        let check = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        let latest = self.latest.clone();
        let post = self.inbox.post();
        std::thread::Builder::new()
            .name("away-check".into())
            .spawn(move || {
                let is_superseded = || latest.load(Ordering::Relaxed) != check;
                if let Some(found) = find_changes(photos, check, is_superseded) {
                    post.send(found);
                }
            })?;
        Ok(())
    }
}

impl State {
    pub(super) fn check_what_changed_while_away(
        &mut self,
        items: &Arc<[Item]>,
        known: KnownReadings,
    ) {
        if known.knows_nothing() {
            return;
        }
        let checked_since = std::mem::replace(&mut self.folder.read_at, known.read_at);
        let photos = PhotosToCheck {
            items: items.clone(),
            sizes_by_index: known_sizes_by_index(&known),
            read_at: known.read_at,
            checked_since,
        };
        if let Err(source) = self.away_check.start(photos) {
            self.report_problem(
                "Cannot check folder for changes",
                &AppError::SpawnWorkerThread { source },
            );
        }
    }

    pub(crate) fn apply_changes_found_while_away(&mut self, transaction: &mut Tx) -> bool {
        let mut view_changed = false;
        for found in self.away_check.inbox.take() {
            if self.away_check.is_latest(found.check) {
                self.show_changes_found_while_away(found, transaction);
                view_changed = true;
            }
        }
        view_changed
    }

    fn show_changes_found_while_away(&mut self, found: ChangesFound, transaction: &mut Tx) {
        self.folder.read_at = found.checked_since;
        if found.changed.is_empty() {
            return;
        }
        let place = self.place_to_keep_while_refreshing();
        for (index, photo) in found.changed {
            self.update_photo(index, photo);
        }
        self.reorder(transaction);
        if let Some(place) = place {
            self.keep_place_in_grid(place, transaction);
        }
        self.show_current_photo_in_inspector();
    }
}

fn known_sizes_by_index(known: &KnownReadings) -> Vec<(usize, u64)> {
    (known.readings())
        .map(|(index, reading)| (index, reading.file_size))
        .collect()
}

fn find_changes(
    photos: PhotosToCheck,
    check: u64,
    is_superseded: impl Fn() -> bool,
) -> Option<ChangesFound> {
    let mut changed = Vec::new();
    for (index, known_size) in photos.sizes_by_index {
        if is_superseded() {
            return None;
        }
        let Some(item) = photos.items.get(index) else {
            continue;
        };
        let rescanned = inspect(item.clone(), Some(known_size), photos.read_at);
        if rescanned.was_read_again() {
            changed.push((index, rescanned));
        }
    }
    Some(ChangesFound {
        check,
        checked_since: photos.checked_since,
        changed,
    })
}
