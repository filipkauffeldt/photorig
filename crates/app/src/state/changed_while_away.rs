use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use rune::{Tx, Waker};

use super::folder_list::KnownReadings;
use super::photos::Shown;
use super::refresh::KeptEdits;
use super::refresh::{RescannedPhoto, inspect};
use super::{BatchJobHandle, Photos, State};
use crate::contained_panic::contain_a_panic;
use crate::error::AppError;
use crate::inbox::Inbox;
use crate::library::Item;
use crate::metadata::{SaveFence, UnsavedChanges};
use crate::work_gate::WorkGate;

struct PhotoToCheck {
    index: usize,
    known_size: Option<u64>,
    shown: Shown,
}

pub(super) struct ChangedPhoto {
    pub(super) index: usize,
    pub(super) shown_when_checked: Shown,
    pub(super) rescanned: RescannedPhoto,
}

struct PhotosToCheck {
    items: Arc<[Item]>,
    photos: Vec<PhotoToCheck>,
    read_at: SystemTime,
}

enum ReadFor {
    ReturnToFolder {
        check: u64,
        checked_since: SystemTime,
    },
    Discard(BatchJobHandle),
}

struct ChangesFound {
    read_for: ReadFor,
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

    #[cfg(test)]
    pub(crate) fn release_the_worker_into_a_panic(&self) {
        self.gate.release_into_a_panic();
    }

    fn is_latest(&self, check: u64) -> bool {
        self.latest.load(Ordering::Relaxed) == check
    }

    fn start(
        &mut self,
        photos: PhotosToCheck,
        checked_since: SystemTime,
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
                    find_changes(photos, &unsaved, is_superseded)
                });
                if let Some(changed) = found {
                    let read_for = ReadFor::ReturnToFolder {
                        check,
                        checked_since,
                    };
                    post.send(ChangesFound { read_for, changed });
                }
            })?;
        self.is_unanswered = true;
        Ok(())
    }

    fn start_after_discard(
        &self,
        photos: PhotosToCheck,
        saves_flushed: SaveFence,
        unsaved: UnsavedChanges,
        job: BatchJobHandle,
    ) -> std::io::Result<()> {
        let post = self.inbox.post();
        let gate = self.gate.clone();
        std::thread::Builder::new()
            .name("discard-reread".into())
            .spawn(move || {
                saves_flushed.wait();
                // Whatever happens, the answer releases the photos.
                let changed = contain_a_panic(|| {
                    gate.wait_while_held();
                    photorig_meta::listing_each_folder_once(|| {
                        find_changes(photos, &unsaved, || false)
                    })
                });
                post.send(ChangesFound {
                    read_for: ReadFor::Discard(job),
                    changed: changed.ok().flatten().unwrap_or_default(),
                });
            })?;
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
        if self.holds.photos_are_held() {
            self.folder.read_at = known.read_at;
            self.holds.postpone_the_refresh();
            return;
        }
        let checked_since = std::mem::replace(&mut self.folder.read_at, known.read_at);
        let photos = PhotosToCheck {
            items: items.clone(),
            photos: photos_to_check(&self.photos, &known),
            read_at: known.read_at,
        };
        let unsaved = self.metadata.unsaved();
        let started = (self.away_check).start(photos, checked_since, saves_flushed, unsaved);
        if let Err(source) = started {
            self.notices.report_problem(
                "Cannot check folder for changes",
                &AppError::SpawnWorkerThread { source },
            );
        }
    }

    pub(super) fn read_again_after_discard(
        &self,
        indices: &[usize],
        saves_flushed: SaveFence,
        job: BatchJobHandle,
    ) -> std::io::Result<()> {
        let photos = PhotosToCheck {
            items: self.loader.items(),
            photos: (indices.iter())
                .filter_map(|&index| {
                    Some(PhotoToCheck {
                        index,
                        known_size: None,
                        shown: self.photos.shown_of(index)?,
                    })
                })
                .collect(),
            read_at: self.folder.read_at,
        };
        let unsaved = self.metadata.unsaved();
        (self.away_check).start_after_discard(photos, saves_flushed, unsaved, job)
    }

    pub(crate) fn apply_changes_found_while_away(&mut self, transaction: &mut Tx) -> bool {
        let mut view_changed = false;
        for found in self.away_check.inbox.take() {
            match found.read_for {
                ReadFor::ReturnToFolder {
                    check,
                    checked_since,
                } => {
                    if self.away_check.is_latest(check) {
                        self.away_check.is_unanswered = false;
                        self.show_changes_found_while_away(
                            found.changed,
                            checked_since,
                            transaction,
                        );
                        view_changed = true;
                    }
                }
                ReadFor::Discard(job) => {
                    self.show_photos_read_after_discard(found.changed, transaction);
                    job.finish();
                    self.resume_what_waited_for_the_photos(transaction);
                    view_changed = true;
                }
            }
        }
        view_changed
    }

    fn show_changes_found_while_away(
        &mut self,
        changed: Vec<ChangedPhoto>,
        checked_since: SystemTime,
        transaction: &mut Tx,
    ) {
        self.folder.read_at = checked_since;
        if !changed.is_empty() {
            self.show_changed_photos(changed, transaction);
        }
    }

    pub(super) fn show_changed_photos(&mut self, changed: Vec<ChangedPhoto>, transaction: &mut Tx) {
        let place = self.place_to_keep_while_refreshing();
        for changed in changed {
            let kept = KeptEdits::since(
                Some(changed.shown_when_checked),
                self.photos.shown_of(changed.index),
            );
            self.update_photo(changed.index, changed.rescanned, kept);
        }
        self.reorder(transaction);
        if let Some(place) = place {
            self.keep_place_in_grid(place, transaction);
        }
        self.open_again_what_is_awaited(transaction);
        self.show_current_photo_in_inspector();
    }
}

fn find_changes(
    photos: PhotosToCheck,
    unsaved: &UnsavedChanges,
    is_superseded: impl Fn() -> bool,
) -> Option<Vec<ChangedPhoto>> {
    let mut changed = Vec::new();
    for photo in photos.photos {
        if is_superseded() {
            return None;
        }
        let Some(item) = photos.items.get(photo.index) else {
            continue;
        };
        let rescanned = inspect(item.clone(), photo.known_size, photos.read_at, unsaved);
        if rescanned.was_read_again() {
            changed.push(ChangedPhoto {
                index: photo.index,
                shown_when_checked: photo.shown,
                rescanned,
            });
        }
    }
    Some(changed)
}

fn photos_to_check(photos: &Photos, known: &KnownReadings) -> Vec<PhotoToCheck> {
    (known.readings())
        .filter_map(|(index, reading)| {
            Some(PhotoToCheck {
                index,
                known_size: Some(reading.file_size),
                shown: photos.shown_of(index)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use photorig_core::{Action, Rating};
    use photorig_meta::Crop;

    use super::*;
    use crate::state::tests::five_column_state;

    fn changes_found_for_the_first_photo_read_before(shown: Shown) -> Vec<ChangedPhoto> {
        vec![ChangedPhoto {
            index: 0,
            shown_when_checked: shown,
            rescanned: inspect(
                Item::Synthetic(0),
                None,
                SystemTime::UNIX_EPOCH,
                &UnsavedChanges::default(),
            ),
        }]
    }

    #[test]
    fn a_rating_given_while_the_check_was_running_survives_its_result() {
        let mut state = five_column_state(3);
        let shown_when_checked = state.photos.shown_of(0).unwrap();
        state.select(0);
        state.apply(Action::Rate3, &mut Tx::default());
        state.select(2);

        state.show_changes_found_while_away(
            changes_found_for_the_first_photo_read_before(shown_when_checked),
            SystemTime::UNIX_EPOCH,
            &mut Tx::default(),
        );

        assert_eq!(state.photos.records()[0].rating, Rating::new(3).unwrap());
    }

    #[test]
    fn a_crop_made_while_the_check_was_running_survives_its_result() {
        let mut state = five_column_state(3);
        let shown_when_checked = state.photos.shown_of(0).unwrap();
        let crop = Crop {
            left: 0.1,
            top: 0.2,
            right: 0.9,
            bottom: 0.8,
            angle_degrees: 0.0,
        };
        state.crop_photo(0, Some(crop));

        state.show_changes_found_while_away(
            changes_found_for_the_first_photo_read_before(shown_when_checked),
            SystemTime::UNIX_EPOCH,
            &mut Tx::default(),
        );

        assert_eq!(state.photos.crop_of(0), Some(crop));
    }
}
