use std::collections::HashMap;
use std::path::PathBuf;

use photorig_core::{ImageId, Orientation};

use super::Photos;
use crate::facts::read_capture_facts;
use crate::metadata::Marks;
use crate::state::rotation::{self, QuarterTurns};

impl Photos {
    pub(crate) fn turns_of(&self, index: usize) -> QuarterTurns {
        let wanted = self.orientations.get(&index);
        let stored = self.records.get(index).map(|record| record.orientation);
        match (stored, wanted) {
            (Some(stored), Some(&wanted)) => {
                rotation::turns_from(stored, wanted).unwrap_or_default()
            }
            _ => QuarterTurns::default(),
        }
    }

    pub(crate) fn orientation_of(&self, index: usize) -> Orientation {
        let stored = self.records.get(index).map(|record| record.orientation);
        let wanted = self.orientations.get(&index).copied();
        wanted.or(stored).unwrap_or_default()
    }

    pub(in crate::state) fn read_camera_orientation_if_unknown(&mut self, index: usize) {
        let Some(record) = self.records.get_mut(index) else {
            return;
        };
        if record.capture_time.is_none() {
            record.orientation = read_capture_facts(&record.path).orientation;
        }
    }

    pub(in crate::state) fn marks_shown_of(&self, index: usize) -> Option<Marks> {
        let record = self.records.get(index)?;
        Some(Marks {
            rating: record.rating,
            label: record.label,
            tagged: record.tagged,
            orientation: self.orientations.get(&index).copied(),
        })
    }

    pub(in crate::state) fn marks_shown_by_path(&self) -> HashMap<PathBuf, Marks> {
        self.indices_of_listed_photos_by_path()
            .into_iter()
            .filter_map(|(path, index)| Some((path.to_owned(), self.marks_shown_of(index)?)))
            .collect()
    }

    pub(in crate::state) fn show_marks_read_from_disk(&mut self, photo: ImageId, marks: Marks) {
        let at_its_ingest_position = self.records.get_mut(photo.0 as usize);
        let Some(record) = at_its_ingest_position.filter(|record| record.id == photo) else {
            return;
        };
        if let Some(orientation) = marks.orientation {
            self.orientations
                .entry(photo.0 as usize)
                .or_insert(orientation);
        }
        let unmarked = !record.tagged && record.label.is_none() && record.rating.0 == 0;
        if unmarked {
            record.rating = marks.rating;
            record.label = marks.label;
            record.tagged = marks.tagged;
            self.counts_stale = true;
        }
    }
}
