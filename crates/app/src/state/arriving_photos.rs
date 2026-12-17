use std::path::{Path, PathBuf};

use photorig_core::{CardId, ImageId, ImageRecord};
use rune::Tx;

use super::{Placeholder, State, unculled_record};
use crate::ingest::{Arrival, ArrivalKey, ArrivalState};
use crate::library::{self, Item};
use crate::metadata::scan_sidecar;

impl State {
    pub(super) fn list_arrivals(&mut self, card: CardId, files: Vec<(ImageId, PathBuf)>) {
        let Some(destination) = self.ingest.destination_of_card.get(&card).cloned() else {
            return;
        };
        let shows_destination = self.folder.holds(&destination);
        for (photo, source) in files {
            let key = ArrivalKey { card, photo };
            self.ingest.arrivals.list(Arrival {
                key,
                source: source.clone(),
                destination: destination.clone(),
                state: ArrivalState::Copying,
            });
            if shows_destination {
                self.append_placeholder(key, source, Placeholder::Copying);
            }
        }
    }

    pub(super) fn land(
        &mut self,
        key: ArrivalKey,
        record: ImageRecord,
        preview_jpeg: Option<Vec<u8>>,
        transaction: &mut Tx,
    ) {
        let Some(arrival) = self.ingest.arrivals.get_mut(key) else {
            return;
        };
        arrival.state = ArrivalState::Landed(Box::new(record.clone()));
        let destination = arrival.destination.clone();
        if self.is_following_into_the_receiving_folder(&destination, &record) {
            self.follow_into_the_receiving_folder(&record, preview_jpeg, transaction);
            return;
        }
        let bound = self.ingest.record_of_arrival.get(&key).copied();
        let belongs_here =
            (self.folder.members.iter()).any(|folder| library::lists(folder, &record.path));
        if let (Some(placeholder), false) = (bound, belongs_here) {
            self.photos
                .placeholders
                .set(placeholder, Placeholder::Withdrawn);
            return;
        }
        let index = match (bound, self.index_of_path(&record.path)) {
            (Some(placeholder), Some(listed)) if placeholder != listed => {
                self.photos
                    .placeholders
                    .set(placeholder, Placeholder::Withdrawn);
                listed
            }
            (Some(index), _) | (None, Some(index)) => index,
            (None, None) if belongs_here => self.append_record(record.clone()),
            (None, None) => return,
        };
        self.ingest.record_of_arrival.insert(key, index);
        self.fill_record(index, record, preview_jpeg);
    }

    fn is_following_into_the_receiving_folder(
        &self,
        destination: &Path,
        record: &ImageRecord,
    ) -> bool {
        let shows_destination = self.folder.holds(destination);
        let received_below_it = record
            .path
            .parent()
            .is_some_and(|folder| folder != destination);
        self.ingest.follows_arrivals && shows_destination && received_below_it
    }

    fn follow_into_the_receiving_folder(
        &mut self,
        record: &ImageRecord,
        preview_jpeg: Option<Vec<u8>>,
        transaction: &mut Tx,
    ) {
        let Some(receiving_folder) = record.path.parent() else {
            return;
        };
        self.open_folder(receiving_folder, transaction);
        self.ingest.follows_arrivals = true;
        if let (Some(preview), Some(index)) = (preview_jpeg, self.index_of_path(&record.path)) {
            self.loader
                .offer_preview(index, preview, record.orientation);
        }
    }

    fn fill_record(&mut self, index: usize, landed: ImageRecord, preview_jpeg: Option<Vec<u8>>) {
        let orientation = landed.orientation;
        self.loader.replace(index, item_of(&landed));
        if let Some(preview) = preview_jpeg {
            self.loader.offer_preview(index, preview, orientation);
        }
        self.photos.placeholders.remove(index);
        let Some(record) = self.photos.records.get_mut(index) else {
            return;
        };
        *record = ImageRecord {
            id: record.id,
            tagged: record.tagged,
            rating: record.rating,
            label: record.label,
            ..landed
        };
        let (photo, path) = (record.id, record.path.clone());
        if let Some(found) = scan_sidecar(photo, &path) {
            self.show_scanned_photo(found);
        }
    }

    pub(super) fn index_of_path(&self, path: &Path) -> Option<usize> {
        (0..self.photos.records.len()).find(|&index| {
            !self.photos.placeholders.contains(index) && self.photos.records[index].path == path
        })
    }

    pub(super) fn append_record(&mut self, mut record: ImageRecord) -> usize {
        let index = self.photos.records.len();
        record.id = ImageId(index as u64);
        self.loader.append(item_of(&record));
        self.photos.records.push(record);
        index
    }

    fn append_placeholder(&mut self, key: ArrivalKey, source: PathBuf, shown: Placeholder) {
        let item = Item::File {
            path: source,
            companion: None,
            voice_memo: None,
        };
        let index = self.append_record(unculled_record(self.photos.records.len(), &item));
        self.photos.placeholders.set(index, shown);
        self.ingest.record_of_arrival.insert(key, index);
    }

    pub(super) fn give_up_on(&mut self, key: ArrivalKey, shown: Placeholder) {
        let Some(arrival) = self.ingest.arrivals.get_mut(key) else {
            return;
        };
        if arrival.state != ArrivalState::Copying {
            return;
        }
        arrival.state = match shown {
            Placeholder::Failed => ArrivalState::Failed,
            Placeholder::Copying | Placeholder::Withdrawn => ArrivalState::Withdrawn,
        };
        if let Some(&index) = self.ingest.record_of_arrival.get(&key) {
            self.photos.placeholders.set(index, shown);
        }
    }

    pub(super) fn withdraw_unfinished(&mut self, card: CardId) {
        for key in self.ingest.arrivals.withdraw_those_still_copying(card) {
            if let Some(&index) = self.ingest.record_of_arrival.get(&key) {
                self.photos.placeholders.set(index, Placeholder::Withdrawn);
            }
        }
    }

    pub(super) fn show_arrivals_of_the_open_folder(&mut self, transaction: &mut Tx) {
        let arrivals: Vec<Arrival> = (self.folder.members.iter())
            .flat_map(|folder| self.ingest.arrivals.shown_in(folder))
            .cloned()
            .collect();
        if arrivals.is_empty() {
            return;
        }
        for arrival in arrivals {
            self.show_arrival(arrival);
        }
        self.reorder(transaction);
    }

    fn show_arrival(&mut self, arrival: Arrival) {
        match arrival.state {
            ArrivalState::Copying => {
                self.append_placeholder(arrival.key, arrival.source, Placeholder::Copying)
            }
            ArrivalState::Failed => {
                self.append_placeholder(arrival.key, arrival.source, Placeholder::Failed)
            }
            ArrivalState::Landed(record) => self.show_landed_arrival(arrival.key, *record),
            ArrivalState::Withdrawn => {}
        }
    }

    fn show_landed_arrival(&mut self, key: ArrivalKey, record: ImageRecord) {
        let index = match self.index_of_path(&record.path) {
            Some(index) => index,
            None if record.path.is_file() => self.append_record(record.clone()),
            None => return,
        };
        self.ingest.record_of_arrival.insert(key, index);
        self.fill_record(index, record, None);
    }
}

fn item_of(record: &ImageRecord) -> Item {
    Item::File {
        path: record.path.clone(),
        companion: record.companion.clone(),
        voice_memo: record.voice_memo.clone(),
    }
}
