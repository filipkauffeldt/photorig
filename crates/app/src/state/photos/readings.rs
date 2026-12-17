use chrono::NaiveDateTime;
use photorig_core::ImageId;
use photorig_preview::FocusPoints;

use super::Photos;
use crate::focus_geometry::focus_center_in_picture;
use crate::metadata::MarkScan;
use crate::sample;
use crate::shooting_info::read_shooting_info;
use crate::state::session_readings::KnownReadings;

impl Photos {
    pub(crate) fn has_read_every_capture_fact(&self) -> bool {
        self.facts_awaited == 0
    }

    pub(crate) fn has_read_every_photo(&self) -> bool {
        self.has_read_every_capture_fact() && self.marks_loaded
    }

    pub(in crate::state) fn has_scanned_every_sidecar(&self) -> bool {
        (self.mark_scan.as_ref()).is_some_and(MarkScan::has_found_everything)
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
            if let Some(orientation) = reading.marks.orientation {
                self.orientations.insert(index, orientation);
            }
            if let Some(crop) = reading.crop {
                self.crops.insert(record.id, crop);
            }
        }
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
