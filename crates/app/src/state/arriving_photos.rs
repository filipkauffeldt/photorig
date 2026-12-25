use std::path::{Path, PathBuf};

use photorig_core::{CardId, ImageId, ImageRecord};
use photorig_meta::PhotoMetadata;
use rune::Tx;

use super::{Photos, Placeholder, State, unculled_record};
use crate::ingest::{Arrival, ArrivalKey, ArrivalState, ReadOnArrival};
use crate::library::{self, Item};
use crate::metadata::{HalvesRead, Marks, scan_sidecar};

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
                partner: None,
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
        read: ReadOnArrival,
        transaction: &mut Tx,
    ) {
        let Some(arrival) = self.ingest.arrivals.land(key, record.clone()) else {
            return;
        };
        let destination = arrival.destination.clone();
        let partner = arrival.partner.clone();
        let lone_half = partner.as_deref().and_then(|partner| {
            let listed = self.photos.index_of_path(partner)?;
            let has_no_other = self.photos.record(listed)?.companion.is_none();
            has_no_other.then_some(listed)
        });
        let mut joined = None;
        if let Some(partner) = partner {
            let first_half = self.first_half_of(key, &partner, lone_half, &record);
            self.ingest.arrivals.withdraw_other_halves(key, &record);
            let halves = read.halves.map(|halves| *halves);
            joined = Some(self.join_metadata(lone_half, &partner, &record, halves));
            if partner != record.path {
                self.uploads.follow_the_shown_file(&partner, &record.path);
            }
            let of_the_pair = joined.as_ref().and_then(Option::as_ref);
            let camera = read.camera_crop;
            self.auto_send_the_second_half(first_half, lone_half, &record, of_the_pair, camera);
        }
        if self.is_following_into_the_receiving_folder(&destination, &record) {
            self.follow_into_the_receiving_folder(&record, preview_jpeg, transaction);
            return;
        }
        let bound = self.ingest.record_of_arrival.get(&key).copied();
        let belongs_here =
            (self.folder.members.iter()).any(|folder| library::lists(folder, &record.path));
        if let (Some(placeholder), false) = (bound, belongs_here) {
            self.photos.withdraw(placeholder);
            return;
        }
        let listed = lone_half.or_else(|| self.photos.index_of_path(&record.path));
        let index = match (bound, listed) {
            (Some(placeholder), Some(listed)) if placeholder != listed => {
                self.photos.withdraw(placeholder);
                listed
            }
            (Some(index), _) | (None, Some(index)) => index,
            (None, None) if belongs_here => self.append_record(record.clone()),
            (None, None) => return,
        };
        self.ingest.record_of_arrival.insert(key, index);
        self.photos.withdraw_companion_listed_alone(index, &record);
        let photo = self.photos.records()[index].id;
        self.photos.adopt_camera_crop(photo, read.camera_crop);
        match joined {
            Some(of_the_pair) => self.fill_joined_record(index, record, preview_jpeg, of_the_pair),
            None => self.fill_record(index, record, preview_jpeg),
        }
        if lone_half.is_some() {
            self.photos.adopt_marks_held_for(&[index], &self.metadata);
        }
    }

    // As it was while it was the only file of the shot.
    fn first_half_of(
        &self,
        newcomer: ArrivalKey,
        partner: &Path,
        lone_half: Option<usize>,
        pair: &ImageRecord,
    ) -> ImageRecord {
        let listed = lone_half.and_then(|index| self.photos.record(index));
        let landed = || self.ingest.arrivals.landed_before(newcomer, partner);
        match listed.or_else(landed) {
            Some(first_half) => first_half.clone(),
            None => ImageRecord {
                path: partner.to_owned(),
                companion: None,
                ..pair.clone()
            },
        }
    }

    fn join_metadata(
        &mut self,
        lone_half: Option<usize>,
        partner: &Path,
        pair: &ImageRecord,
        halves: Option<HalvesRead>,
    ) -> Option<PhotoMetadata> {
        let listed = lone_half.and_then(|index| self.photos.record(index));
        let photo = listed.map(|record| record.id);
        match self.metadata.join_halves(photo, partner, pair, halves) {
            Ok(of_the_pair) => of_the_pair,
            Err(error) => {
                self.notices
                    .report_problem("Metadata not copied to the other file", &error);
                None
            }
        }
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
        // A folder still being listed is one the person chose after the destination.
        !self.folder_listing.is_listing()
            && self.browsing.awaits_arrivals_at_the_top()
            && shows_destination
            && received_below_it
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
        self.finish_listing_folders(transaction);
        self.browsing.follow_arrivals();
        if let (Some(preview), Some(index)) =
            (preview_jpeg, self.photos.index_of_path(&record.path))
        {
            self.loader
                .offer_preview(index, preview, record.orientation);
        }
    }

    fn fill_record(&mut self, index: usize, landed: ImageRecord, preview_jpeg: Option<Vec<u8>>) {
        let Some((photo, path)) = self.show_landed_file(index, landed, preview_jpeg) else {
            return;
        };
        if let Some(found) = scan_sidecar(photo, &path, &self.metadata.unsaved()) {
            self.show_scanned_photo(found);
        }
        self.metadata.note_scanned(&[photo]);
    }

    // What a join read is shown instead of reading the sidecar here.
    fn fill_joined_record(
        &mut self,
        index: usize,
        landed: ImageRecord,
        preview_jpeg: Option<Vec<u8>>,
        of_the_pair: Option<PhotoMetadata>,
    ) {
        let Some((photo, _)) = self.show_landed_file(index, landed, preview_jpeg) else {
            return;
        };
        if let Some(of_the_pair) = of_the_pair {
            self.photos
                .show_marks_of_joined_halves(photo, Marks::of(&of_the_pair));
            self.photos.adopt_crop(photo, of_the_pair.crop);
            self.metadata.note_scanned_fields(photo, of_the_pair.fields);
        }
        self.metadata.note_scanned(&[photo]);
    }

    fn show_landed_file(
        &mut self,
        index: usize,
        landed: ImageRecord,
        preview_jpeg: Option<Vec<u8>>,
    ) -> Option<(ImageId, PathBuf)> {
        let orientation = landed.orientation;
        self.loader.replace(index, item_of(&landed));
        if let Some(preview) = preview_jpeg {
            self.loader.offer_preview(index, preview, orientation);
        }
        self.photos.fill_placeholder(index, landed)
    }

    pub(super) fn append_record(&mut self, record: ImageRecord) -> usize {
        self.loader.append(item_of(&record));
        self.photos.append(record)
    }

    fn append_placeholder(&mut self, key: ArrivalKey, source: PathBuf, shown: Placeholder) {
        let item = Item::File {
            path: source,
            companion: None,
            voice_memo: None,
        };
        let record = unculled_record(self.photos.image_count(), &item);
        self.metadata.expect_a_scan_of([record.id]);
        let index = self.append_record(record);
        self.photos.show_placeholder(index, shown);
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
        if let Some(index) = self.placeholder_still_copying(key) {
            self.photos.show_placeholder(index, shown);
        }
    }

    // A photo offered again is still bound to the photo that landed, which must stay.
    fn placeholder_still_copying(&self, key: ArrivalKey) -> Option<usize> {
        let index = *self.ingest.record_of_arrival.get(&key)?;
        (self.photos.placeholders().get(index) == Some(Placeholder::Copying)).then_some(index)
    }

    pub(super) fn withdraw_unfinished(&mut self, card: CardId) {
        for key in self.ingest.arrivals.withdraw_those_still_copying(card) {
            if let Some(index) = self.placeholder_still_copying(key) {
                self.photos.withdraw(index);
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
        let index = match self.photos.index_of_path(&record.path) {
            Some(index) => index,
            None if record.path.is_file() => self.append_record(record.clone()),
            None => return,
        };
        self.ingest.record_of_arrival.insert(key, index);
        self.fill_record(index, record, None);
    }
}

impl Photos {
    fn withdraw_companion_listed_alone(&mut self, index: usize, record: &ImageRecord) {
        let Some(companion) = &record.companion else {
            return;
        };
        if let Some(alone) = self.index_of_path(companion)
            && alone != index
        {
            self.withdraw(alone);
        }
    }
}

fn item_of(record: &ImageRecord) -> Item {
    Item::File {
        path: record.path.clone(),
        companion: record.companion.clone(),
        voice_memo: record.voice_memo.clone(),
    }
}
