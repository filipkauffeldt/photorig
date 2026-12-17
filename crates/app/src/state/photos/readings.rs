use std::path::PathBuf;

use chrono::NaiveDateTime;
use photorig_core::ImageId;
use photorig_preview::FocusPoints;
use rune::Waker;

use super::Photos;
use crate::focus_geometry::focus_center_in_picture;
use crate::loader::ReadFacts;
use crate::metadata::{MarkScan, ScannedPhoto};
use crate::sample;
use crate::shooting_info::{ShootingInfo, read_shooting_info};
use crate::state::session_readings::KnownReadings;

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
            if let Some(record) = self.records.get_mut(read.index) {
                read.facts.apply_to(record);
                record.file_size = read.file_size;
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
            record.rating = reading.marks.rating;
            record.label = reading.marks.label;
            record.tagged = reading.marks.tagged;
            self.counts_stale = true;
            if let Some(orientation) = reading.marks.orientation {
                self.orientations.insert(index, orientation);
            }
            if let Some(crop) = reading.crop {
                self.crops.insert(record.id, crop);
            }
        }
    }

    pub(in crate::state) fn start_reading_marks(
        &mut self,
        photos_to_scan: Vec<(ImageId, PathBuf)>,
    ) -> std::io::Result<()> {
        self.mark_scan = None;
        self.marks_loaded = photos_to_scan.is_empty();
        if self.marks_loaded {
            return Ok(());
        }
        let scan = MarkScan::of(photos_to_scan).inspect_err(|_| self.marks_loaded = true)?;
        self.mark_scan = Some(scan);
        Ok(())
    }

    pub(in crate::state) fn wake_mark_scan_through(&self, waker: &Waker) {
        if let Some(scan) = &self.mark_scan {
            scan.wake_through(waker.clone());
        }
    }

    pub(in crate::state) fn take_scanned_marks(&self) -> Vec<ScannedPhoto> {
        self.mark_scan
            .as_ref()
            .map(MarkScan::take_found)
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
        }
    }

    pub(crate) fn shooting_info_of(&self, photo: ImageId) -> Option<&ShootingInfo> {
        self.shooting_info.get(&photo)
    }

    pub(in crate::state) fn read_shooting_info_of(&mut self, index: usize) {
        let Some(record) = self.records.get_mut(index) else {
            return;
        };
        let shows_sample_content = self.shows_sample_content;
        self.shooting_info
            .entry(record.id)
            .or_insert_with(|| match shows_sample_content {
                true => sample::shooting_info(),
                false => read_shooting_info(record),
            });
    }

    pub(in crate::state) fn forget_what_was_read_of(&mut self, index: usize) -> Option<ImageId> {
        let photo = self.records.get(index)?.id;
        self.shooting_info.remove(&photo);
        self.orientations.remove(&index);
        self.crops.remove(&photo);
        Some(photo)
    }

    pub(in crate::state) fn recorded_size_of(&self, index: usize) -> Option<(u32, u32)> {
        let photo = self.records.get(index)?.id;
        self.shooting_info.get(&photo)?.size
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
