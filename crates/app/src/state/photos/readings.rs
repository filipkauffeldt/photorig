use std::path::PathBuf;

use chrono::NaiveDateTime;
use photorig_core::{ImageId, ImageRecord};
use photorig_preview::FocusPoints;
use rune::Waker;

use super::Photos;
use crate::facts::CaptureFacts;
use crate::focus_geometry::focus_center_in_picture;
use crate::metadata::{PhotoScan, ReadPhoto, SaveFence, UnsavedChanges};
use crate::sample;
use crate::shooting_info::{
    ShootingInfo, ShootingInfoRead, ShootingInfoRequest, read_shooting_info,
};
use crate::state::folder_list::KnownReadings;
use crate::state::slow_job::WorkCounts;

impl Photos {
    pub(crate) fn shows_sample_content(&self) -> bool {
        self.shows_sample_content
    }

    pub(in crate::state) fn mark_as_sample_content(&mut self) {
        self.shows_sample_content = true;
    }

    pub(crate) fn has_read_every_photo(&self) -> bool {
        self.every_photo_is_read
    }

    pub(in crate::state) fn was_reread_since_listed(&self, photo: ImageId) -> bool {
        self.reread_since_listed.contains(&(photo.0 as usize))
    }

    pub(in crate::state) fn show_capture_facts_read_from_disk(
        &mut self,
        photo: ImageId,
        mut facts: CaptureFacts,
        file_size: u64,
    ) {
        let was_shifted = self.shifted_since_listed.contains(&photo);
        let Some(record) = self.record_with_id_mut(photo) else {
            return;
        };
        if was_shifted {
            facts.capture_time = record.capture_time;
        }
        let camera = facts.camera_crop;
        facts.apply_to(record);
        record.file_size = file_size;
        self.adopt_camera_crop(photo, camera);
    }

    pub(in crate::state) fn show_known_facts_and_marks(&mut self, known: &mut KnownReadings) {
        for (index, reading) in known.readings_mut() {
            let Some(record) = self.records.get_mut(index) else {
                continue;
            };
            std::mem::take(&mut reading.facts).apply_to(record);
            record.file_size = reading.file_size;
            self.counts_stale = true;
            let marks = reading.marks;
            record.rating = marks.rating;
            record.label = marks.label;
            record.tagged = marks.tagged;
            if let Some(orientation) = marks.orientation {
                self.orientations.insert(index, orientation);
            }
            let photo = record.id;
            self.hold_crop(photo, reading.crop);
        }
    }

    pub(in crate::state) fn start_reading(
        &mut self,
        unread: Vec<(ImageId, PathBuf)>,
        saves_flushed: SaveFence,
        unsaved: UnsavedChanges,
    ) {
        self.every_photo_is_read = unread.is_empty();
        self.unread_count = unread.len();
        self.scan = (!unread.is_empty())
            .then(|| PhotoScan::of(unread, saves_flushed, unsaved, self.scan_gate.clone()));
    }

    pub(in crate::state) fn wait_until_read(&mut self) {
        if let Some(scan) = &mut self.scan {
            scan.wait_until_finished();
        }
    }

    pub(in crate::state) fn wake_scan_through(&self, waker: &Waker) {
        if let Some(scan) = &self.scan {
            scan.wake_through(waker.clone());
        }
    }

    pub(in crate::state) fn take_read_photos(&mut self) -> Vec<ReadPhoto> {
        let read = self
            .scan
            .as_ref()
            .map(PhotoScan::take_read)
            .unwrap_or_default();
        self.unread_count -= read.len();
        read
    }

    pub(in crate::state) fn reading_progress(&self) -> Option<WorkCounts> {
        let total = self.photo_count();
        (!self.every_photo_is_read).then(|| WorkCounts {
            done: total.saturating_sub(self.unread_count),
            total,
        })
    }

    pub(in crate::state) fn scan_has_finished(&self) -> bool {
        self.scan
            .as_ref()
            .is_some_and(PhotoScan::has_read_everything)
    }

    pub(in crate::state) fn finish_reading(&mut self, scan_had_finished: bool) {
        self.every_photo_is_read |= scan_had_finished;
    }

    pub(in crate::state) fn show_capture_time_of(&mut self, photo: ImageId, time: NaiveDateTime) {
        if let Some(record) = self
            .records
            .get_mut(photo.0 as usize)
            .filter(|record| record.id == photo)
        {
            record.capture_time = Some(time);
            self.shifted_since_listed.insert(photo);
        }
    }

    pub(crate) fn shooting_info_of(&self, photo: ImageId) -> Option<&ShootingInfo> {
        self.shooting_info.get(&photo)
    }

    #[cfg(test)]
    pub(crate) fn has_read_shooting_info_of(&self, photo: ImageId) -> bool {
        self.shooting_info.contains_key(&photo) && !self.partly_known_shooting_info.contains(&photo)
    }

    pub(in crate::state) fn read_shooting_info_of(&mut self, index: usize) {
        let Some(record) = self.records.get_mut(index) else {
            return;
        };
        let was_partly_known = self.partly_known_shooting_info.remove(&record.id);
        let already_read = self.shooting_info.contains_key(&record.id) && !was_partly_known;
        if already_read {
            return;
        }
        let info = match self.shows_sample_content {
            true => sample::shooting_info(),
            false => read_shooting_info(record),
        };
        self.shooting_info.insert(record.id, info);
    }

    pub(in crate::state) fn read_shooting_info_in_background_of(&mut self, index: usize) {
        let Some(record) = self.records.get(index) else {
            return;
        };
        let (photo, record) = (record.id, record.clone());
        let already_read = self.shooting_info.contains_key(&photo)
            && !self.partly_known_shooting_info.contains(&photo);
        if already_read {
            return;
        }
        self.shooting_info
            .entry(photo)
            .or_insert_with(|| ShootingInfo::known_from(&record));
        self.partly_known_shooting_info.insert(photo);
        let request = ShootingInfoRequest {
            generation: self.shooting_info_generation,
            record,
        };
        if let Err(error) = self.shooting_info_worker.request(request) {
            eprintln!("shooting info: {error}; reading it on the UI thread");
            self.read_shooting_info_of(index);
        }
    }

    pub(in crate::state) fn wake_shooting_info_through(&self, waker: Waker) {
        self.shooting_info_reads.wake_through(waker);
    }

    pub(in crate::state) fn take_shooting_info_reads(&mut self) -> bool {
        let arrived = self.shooting_info_reads.take();
        let any_arrived = !arrived.is_empty();
        for read in arrived {
            self.adopt_shooting_info_read(read);
        }
        any_arrived
    }

    fn adopt_shooting_info_read(&mut self, read: ShootingInfoRead) {
        let from_this_listing = read.generation == self.shooting_info_generation;
        if !from_this_listing || !self.partly_known_shooting_info.remove(&read.photo) {
            return;
        }
        self.shooting_info.insert(read.photo, read.info);
        let Some(record) = self.record_with_id_mut(read.photo) else {
            return;
        };
        let unchanged_since_asked =
            CaptureFacts::taken_from(record.clone()) == read.facts_when_asked;
        if unchanged_since_asked {
            read.facts_read.apply_to(record);
        }
    }

    fn record_with_id_mut(&mut self, photo: ImageId) -> Option<&mut ImageRecord> {
        let at_its_ingest_position = photo.0 as usize;
        let position = match self.records.get(at_its_ingest_position) {
            Some(record) if record.id == photo => at_its_ingest_position,
            _ => self.records.iter().position(|record| record.id == photo)?,
        };
        self.records.get_mut(position)
    }

    pub(in crate::state) fn forget_all_shooting_info(&mut self) {
        self.shooting_info.clear();
        self.partly_known_shooting_info.clear();
        self.shooting_info_generation += 1;
        self.preview_sizes.forget_all();
    }

    pub(in crate::state) fn forget_what_was_read_of(&mut self, index: usize) -> Option<ImageId> {
        let photo = self.records.get(index)?.id;
        self.shooting_info.remove(&photo);
        self.partly_known_shooting_info.remove(&photo);
        self.shooting_info_generation += 1;
        self.preview_sizes.forget(photo);
        self.orientations.remove(&index);
        self.crops.remove(&photo);
        Some(photo)
    }

    pub(in crate::state) fn recorded_size_of(&self, index: usize) -> Option<(u32, u32)> {
        let photo = self.records.get(index)?.id;
        self.shooting_info.get(&photo)?.size
    }

    pub(crate) fn shows_only_a_preview_of(&self, index: usize) -> bool {
        let Some(record) = self.records.get(index) else {
            return false;
        };
        self.shooting_info
            .get(&record.id)
            .is_some_and(|info| info.preview_only_size.is_some())
    }

    pub(crate) fn focus_points_of(&self, index: usize) -> Option<&FocusPoints> {
        let photo = self.records.get(index)?.id;
        let focus = &self.shooting_info.get(&photo)?.focus;
        focus.is_known().then_some(focus)
    }

    pub(in crate::state) fn focus_center_in_picture_of(
        &self,
        index: usize,
        picture_width: f32,
        picture_height: f32,
    ) -> Option<(f32, f32)> {
        let area = self.focus_points_of(index)?.primary?;
        Some(focus_center_in_picture(
            area,
            self.orientation_of(index),
            picture_width,
            picture_height,
        ))
    }
}
