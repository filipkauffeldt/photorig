use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use rune::{Tx, Waker};

use super::folder_list::KnownReadings;
use super::refresh::MarksAfterReread;
use super::refresh::{RescannedPhoto, inspect};
use super::{Photos, State};
use crate::error::AppError;
use crate::inbox::Inbox;
use crate::library::Item;
use crate::metadata::{Marks, SaveFence, UnsavedChanges};
use crate::work_gate::WorkGate;

struct PhotoToCheck {
    index: usize,
    known_size: u64,
    marks_shown: Marks,
}

struct ChangedPhoto {
    index: usize,
    marks_shown_when_checked: Marks,
    rescanned: RescannedPhoto,
}

struct PhotosToCheck {
    items: Arc<[Item]>,
    photos: Vec<PhotoToCheck>,
    read_at: SystemTime,
    checked_since: SystemTime,
}

struct ChangesFound {
    check: u64,
    checked_since: SystemTime,
    changed: Vec<ChangedPhoto>,
}

#[derive(Default)]
pub(crate) struct AwayCheck {
    inbox: Inbox<ChangesFound>,
    latest: Arc<AtomicU64>,
    is_unanswered: bool,
    gate: WorkGate,
}

impl AwayCheck {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    pub(super) fn cancel(&mut self) -> bool {
        self.latest.fetch_add(1, Ordering::Relaxed);
        std::mem::take(&mut self.is_unanswered)
    }

    #[cfg(test)]
    pub(crate) fn hold_the_worker(&self) {
        self.gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn release_the_worker(&self) {
        self.gate.release();
    }

    fn is_latest(&self, check: u64) -> bool {
        self.latest.load(Ordering::Relaxed) == check
    }

    fn start(
        &mut self,
        photos: PhotosToCheck,
        saves_flushed: SaveFence,
        unsaved: UnsavedChanges,
    ) -> std::io::Result<()> {
        let check = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        let latest = self.latest.clone();
        let post = self.inbox.post();
        let gate = self.gate.clone();
        std::thread::Builder::new()
            .name("away-check".into())
            .spawn(move || {
                saves_flushed.wait();
                gate.wait_while_held();
                let is_superseded = || latest.load(Ordering::Relaxed) != check;
                let found = photorig_meta::listing_each_folder_once(|| {
                    find_changes(photos, &unsaved, check, is_superseded)
                });
                if let Some(found) = found {
                    post.send(found);
                }
            })?;
        self.is_unanswered = true;
        Ok(())
    }
}

impl State {
    pub(super) fn check_what_changed_while_away(
        &mut self,
        items: &Arc<[Item]>,
        known: KnownReadings,
        saves_flushed: SaveFence,
    ) {
        if known.knows_nothing() {
            return;
        }
        // Files may be moving; the refresh after the operation reads what changed since then.
        if self.photos_are_held() {
            self.folder.read_at = known.read_at;
            self.holds.postpone_the_refresh();
            return;
        }
        let checked_since = std::mem::replace(&mut self.folder.read_at, known.read_at);
        let photos = PhotosToCheck {
            items: items.clone(),
            photos: photos_to_check(&self.photos, &known),
            read_at: known.read_at,
            checked_since,
        };
        let unsaved = self.metadata.unsaved();
        if let Err(source) = self.away_check.start(photos, saves_flushed, unsaved) {
            self.notices.report_problem(
                "Cannot check folder for changes",
                &AppError::SpawnWorkerThread { source },
            );
        }
    }

    pub(crate) fn apply_changes_found_while_away(&mut self, transaction: &mut Tx) -> bool {
        let mut view_changed = false;
        for found in self.away_check.inbox.take() {
            if self.away_check.is_latest(found.check) {
                self.away_check.is_unanswered = false;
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
        for changed in found.changed {
            let marks = MarksAfterReread::keeping_edits(
                self.photos.marks_shown_of(changed.index),
                changed.marks_shown_when_checked,
            );
            self.update_photo(changed.index, changed.rescanned, marks);
        }
        self.reorder(transaction);
        if let Some(place) = place {
            self.keep_place_in_grid(place, transaction);
        }
        self.show_current_photo_in_inspector();
    }
}

fn find_changes(
    photos: PhotosToCheck,
    unsaved: &UnsavedChanges,
    check: u64,
    is_superseded: impl Fn() -> bool,
) -> Option<ChangesFound> {
    let mut changed = Vec::new();
    for photo in photos.photos {
        if is_superseded() {
            return None;
        }
        let Some(item) = photos.items.get(photo.index) else {
            continue;
        };
        let rescanned = inspect(
            item.clone(),
            Some(photo.known_size),
            photos.read_at,
            unsaved,
        );
        if rescanned.was_read_again() {
            changed.push(ChangedPhoto {
                index: photo.index,
                marks_shown_when_checked: photo.marks_shown,
                rescanned,
            });
        }
    }
    Some(ChangesFound {
        check,
        checked_since: photos.checked_since,
        changed,
    })
}

fn photos_to_check(photos: &Photos, known: &KnownReadings) -> Vec<PhotoToCheck> {
    (known.readings())
        .filter_map(|(index, reading)| {
            Some(PhotoToCheck {
                index,
                known_size: reading.file_size,
                marks_shown: photos.marks_shown_of(index)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use photorig_core::{Action, Rating};

    use super::*;
    use crate::state::tests::five_column_state;

    fn changes_found_for_the_first_photo_read_before(marks_shown: Marks) -> ChangesFound {
        ChangesFound {
            check: 1,
            checked_since: SystemTime::UNIX_EPOCH,
            changed: vec![ChangedPhoto {
                index: 0,
                marks_shown_when_checked: marks_shown,
                rescanned: inspect(
                    Item::Synthetic(0),
                    None,
                    SystemTime::UNIX_EPOCH,
                    &UnsavedChanges::default(),
                ),
            }],
        }
    }

    #[test]
    fn a_rating_given_while_the_check_was_running_survives_its_result() {
        let mut state = five_column_state(3);
        let marks_when_checked = state.photos.marks_shown_of(0).unwrap();
        state.select(0);
        state.apply(Action::Rate3, &mut Tx::default());
        state.select(2);

        state.show_changes_found_while_away(
            changes_found_for_the_first_photo_read_before(marks_when_checked),
            &mut Tx::default(),
        );

        assert_eq!(state.photos.records()[0].rating, Rating::new(3).unwrap());
    }
}
