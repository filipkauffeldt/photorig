use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use rune::{Tx, Waker};

use super::State;
use super::refresh::{MarksAfterReread, RescannedPhoto, inspect};
use super::session_readings::KnownReadings;
use crate::error::AppError;
use crate::inbox::Inbox;
use crate::library::Item;
use crate::metadata::Marks;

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
            photos: self.photos_to_check(&known),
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

    fn photos_to_check(&self, known: &KnownReadings) -> Vec<PhotoToCheck> {
        (known.readings())
            .filter_map(|(index, reading)| {
                Some(PhotoToCheck {
                    index,
                    known_size: reading.file_size,
                    marks_shown: self.marks_shown_of(index)?,
                })
            })
            .collect()
    }

    fn marks_after_reread(&self, changed: &ChangedPhoto) -> MarksAfterReread {
        match self.marks_shown_of(changed.index) {
            Some(shown) if shown != changed.marks_shown_when_checked => {
                MarksAfterReread::KeepWhatIsShown(shown)
            }
            _ => MarksAfterReread::ReadFromFile,
        }
    }

    fn show_changes_found_while_away(&mut self, found: ChangesFound, transaction: &mut Tx) {
        self.folder.read_at = found.checked_since;
        if found.changed.is_empty() {
            return;
        }
        let place = self.place_to_keep_while_refreshing();
        for changed in found.changed {
            let marks = self.marks_after_reread(&changed);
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
        let rescanned = inspect(item.clone(), Some(photo.known_size), photos.read_at);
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
                rescanned: inspect(Item::Synthetic(0), None, SystemTime::UNIX_EPOCH),
            }],
        }
    }

    #[test]
    fn a_rating_given_while_the_check_was_running_survives_its_result() {
        let mut state = five_column_state(3);
        let marks_when_checked = state.marks_shown_of(0).unwrap();
        state.select(0);
        state.apply(Action::Rate3, &mut Tx::default());
        state.select(2);

        state.show_changes_found_while_away(
            changes_found_for_the_first_photo_read_before(marks_when_checked),
            &mut Tx::default(),
        );

        assert_eq!(state.records[0].rating, Rating(3));
    }
}
