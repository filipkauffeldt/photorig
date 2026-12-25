use std::collections::HashMap;
use std::path::PathBuf;

use photorig_core::{
    ImageId, ImageRecord, Orientation, Rating, is_heif_path, is_picture_path, is_video_path,
};
use photorig_meta::{Crop, CropStatement};

use super::Photos;
use crate::facts::{CaptureFacts, read_capture_facts};
use crate::held_crop::HeldCrop;
use crate::metadata::{EditedPhotos, Marks};
use crate::state::marking::{self, Mark};
use crate::state::rotation::{self, QuarterTurns, Turn};

#[derive(Debug, Clone, Copy)]
pub(in crate::state) struct Shown {
    pub(in crate::state) marks: Marks,
    pub(in crate::state) stated_crop: CropStatement,
}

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

    pub(crate) fn crop_of(&self, index: usize) -> Option<Crop> {
        self.held_crop_of(index).shown()
    }

    pub(in crate::state) fn held_crop_of(&self, index: usize) -> HeldCrop {
        let held = (self.records.get(index)).and_then(|record| self.crops.get(&record.id));
        held.copied().unwrap_or_default()
    }

    // The crop an export cuts: none for a video or a format PhotoRig does not crop.
    pub(crate) fn crop_to_export(&self, index: usize) -> Option<Crop> {
        let crop = self.crop_of(index)?;
        let path = &self.records.get(index)?.path;
        let is_croppable = !(is_video_path(path) || is_heif_path(path) || is_picture_path(path));
        is_croppable.then_some(crop)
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

    pub(in crate::state) fn shown_of(&self, index: usize) -> Option<Shown> {
        Some(Shown {
            marks: self.marks_shown_of(index)?,
            stated_crop: self.held_crop_of(index).stated,
        })
    }

    pub(in crate::state) fn shown_by_path(&self) -> HashMap<PathBuf, Shown> {
        self.indices_of_listed_photos_by_path()
            .into_iter()
            .filter_map(|(path, index)| Some((path.to_owned(), self.shown_of(index)?)))
            .collect()
    }

    pub(in crate::state) fn mark(&mut self, targets: &[usize], mark: Mark) {
        marking::apply_to_each(&mut self.records, targets, mark);
        self.counts_stale = true;
    }

    pub(in crate::state) fn rotate(&mut self, index: usize, turn: Turn) {
        let turned = rotation::turned(self.orientation_of(index), turn);
        self.orientations.insert(index, turned);
    }

    pub(in crate::state) fn adopt_orientation(
        &mut self,
        index: usize,
        orientation: Option<Orientation>,
    ) {
        match orientation {
            Some(orientation) => self.orientations.insert(index, orientation),
            None => self.orientations.remove(&index),
        };
    }

    pub(in crate::state) fn adopt_orientation_of_the_file(
        &mut self,
        index: usize,
        orientation: Orientation,
    ) -> bool {
        let Some(record) = self.records.get_mut(index) else {
            return false;
        };
        std::mem::replace(&mut record.orientation, orientation) != orientation
    }

    pub(in crate::state) fn read_camera_orientation_if_unknown(&mut self, index: usize) {
        let Some(record) = self.records.get_mut(index) else {
            return;
        };
        if record.capture_time.is_none() {
            record.orientation = read_capture_facts(&record.path).orientation;
        }
    }

    pub(in crate::state) fn adopt_camera_orientation(
        &mut self,
        index: usize,
        orientation: Orientation,
    ) {
        if let Some(record) = self.records.get_mut(index) {
            record.orientation = orientation;
        }
    }

    pub(in crate::state) fn adopt_marks_of_open_photos(&mut self, metadata: &EditedPhotos) {
        for record in &mut self.records {
            adopt_marks_held_by(record, metadata);
        }
        self.counts_stale = true;
    }

    pub(in crate::state) fn adopt_marks_held_for(
        &mut self,
        indices: &[usize],
        metadata: &EditedPhotos,
    ) {
        for &index in indices {
            if let Some(record) = self.records.get_mut(index) {
                adopt_marks_held_by(record, metadata);
            }
        }
        self.counts_stale = true;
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
        let unmarked =
            !record.tagged && record.label.is_none() && record.rating == Rating::default();
        if unmarked {
            record.rating = marks.rating;
            record.label = marks.label;
            record.tagged = marks.tagged;
            self.counts_stale = true;
        }
    }

    pub(in crate::state) fn show_marks_of_joined_halves(&mut self, photo: ImageId, marks: Marks) {
        let Some(record) = self.records.get_mut(photo.0 as usize) else {
            return;
        };
        record.rating = marks.rating;
        record.label = marks.label;
        record.tagged = marks.tagged;
        if let Some(orientation) = marks.orientation {
            self.orientations.insert(photo.0 as usize, orientation);
        }
        self.counts_stale = true;
    }

    pub(in crate::state) fn adopt_crop(&mut self, photo: ImageId, stated: CropStatement) {
        let camera = self.crops.get(&photo).and_then(|held| held.camera);
        self.hold_crop(photo, HeldCrop { stated, camera });
    }

    pub(in crate::state) fn adopt_camera_crop(&mut self, photo: ImageId, camera: Option<Crop>) {
        let held = self.crops.get(&photo).copied().unwrap_or_default();
        self.hold_crop(photo, HeldCrop { camera, ..held });
    }

    pub(super) fn hold_crop(&mut self, photo: ImageId, held: HeldCrop) {
        match held == HeldCrop::default() {
            true => self.crops.remove(&photo),
            false => self.crops.insert(photo, held),
        };
    }

    pub(in crate::state) fn show_reread(
        &mut self,
        index: usize,
        facts: CaptureFacts,
        marks: Marks,
        stated: CropStatement,
    ) -> Option<ImageId> {
        let record = self.records.get_mut(index)?;
        let camera = facts.camera_crop;
        facts.apply_to(record);
        self.reread_since_listed.insert(index);
        record.rating = marks.rating;
        record.label = marks.label;
        record.tagged = marks.tagged;
        let photo = record.id;
        self.counts_stale = true;
        if let Some(orientation) = marks.orientation {
            self.orientations.insert(index, orientation);
        }
        self.hold_crop(photo, HeldCrop { stated, camera });
        Some(photo)
    }
}

fn adopt_marks_held_by(record: &mut ImageRecord, metadata: &EditedPhotos) {
    if let Some(marks) = metadata.marks(record.id) {
        record.rating = marks.rating;
        record.label = marks.label;
        record.tagged = marks.tagged;
    }
}
