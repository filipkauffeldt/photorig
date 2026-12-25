use std::path::PathBuf;

use chrono::NaiveDateTime;
use photorig_core::{ImageId, ImageRecord};
use photorig_preview::FocusPoints;
use rune::Waker;

use super::Photos;
use crate::facts::CaptureFacts;
use crate::focus_geometry::focus_center_in_picture;
use crate::loader::ReadFacts;
use crate::metadata::{MarkScan, SaveFence, ScanBatch, UnsavedChanges};
use crate::sample;
use crate::shooting_info::{
    ShootingInfo, ShootingInfoRead, ShootingInfoRequest, read_shooting_info,
};
use crate::state::folder_list::KnownReadings;

impl Photos {
    pub(crate) fn shows_sample_content(&self) -> bool {
        self.shows_sample_content
    }

    pub(in crate::state) fn mark_as_sample_content(&mut self) {
        self.shows_sample_content = true;
    }

    pub(crate) fn has_read_every_capture_fact(&self) -> bool {
        self.facts_awaited == 0
    }

    pub(crate) fn has_read_every_photo(&self) -> bool {
        self.has_read_every_capture_fact() && self.marks_loaded
    }

    pub(in crate::state) fn record_capture_facts(&mut self, facts: Vec<ReadFacts>) {
        self.facts_awaited = self.facts_awaited.saturating_sub(facts.len());
        for read in facts {
            if self.reread_since_listed.contains(&read.index) {
                continue;
            }
            if let Some(record) = self.records.get_mut(read.index) {
                let mut facts = read.facts;
                if self.shifted_since_listed.contains(&record.id) {
                    facts.capture_time = record.capture_time;
                }
                let (photo, camera) = (record.id, facts.camera_crop);
                facts.apply_to(record);
                record.file_size = read.file_size;
                self.adopt_camera_crop(photo, camera);
            }
        }
    }

    pub(in crate::state) fn show_known_facts_and_marks(&mut self, known: &mut KnownReadings) {
        for (index, reading) in known.readings_mut() {
            let Some(record) = self.records.get_mut(index) else {
                continue;
            };
            std::mem::take(&mut reading.facts).apply_to(record);
            record.file_size = reading.file_size;
            self.counts_stale = true;
            if let Some(marks) = &reading.marks {
                record.rating = marks.rating;
                record.label = marks.label;
                record.tagged = marks.tagged;
                if let Some(orientation) = marks.orientation {
                    self.orientations.insert(index, orientation);
                }
            }
            let photo = record.id;
            self.hold_crop(photo, reading.crop);
        }
    }

    pub(in crate::state) fn start_reading_marks(
        &mut self,
        photos_to_scan: Vec<(ImageId, PathBuf)>,
        saves_flushed: SaveFence,
        unsaved: UnsavedChanges,
    ) -> std::io::Result<()> {
        self.mark_scan = None;
        self.marks_loaded = photos_to_scan.is_empty();
        if self.marks_loaded {
            return Ok(());
        }
        let gate = self.mark_scan_gate.clone();
        let scan = MarkScan::of(photos_to_scan, saves_flushed, unsaved, gate)
            .inspect_err(|_| self.marks_loaded = true)?;
        self.mark_scan = Some(scan);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn hold_the_mark_scans(&self) {
        self.mark_scan_gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn release_the_mark_scans(&self) {
        self.mark_scan_gate.release();
    }

    pub(in crate::state) fn wake_mark_scan_through(&self, waker: &Waker) {
        if let Some(scan) = &self.mark_scan {
            scan.wake_through(waker.clone());
        }
    }

    pub(in crate::state) fn take_scanned_marks(&self) -> ScanBatch {
        self.mark_scan
            .as_ref()
            .map(MarkScan::take_scanned)
            .unwrap_or_default()
    }

    pub(in crate::state) fn has_scanned_every_sidecar(&self) -> bool {
        (self.mark_scan.as_ref()).is_some_and(MarkScan::has_found_everything)
    }

    pub(in crate::state) fn finish_reading_marks(&mut self, scan_had_finished: bool) {
        self.marks_loaded |= scan_had_finished;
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
