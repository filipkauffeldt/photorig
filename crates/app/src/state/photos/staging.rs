use std::path::PathBuf;

use chrono::NaiveDateTime;
use photorig_core::{ColorLabel, ImageId, Rating};
use photorig_meta::{Crop, CropStatement};

use super::Photos;
use crate::shooting_info::ShootingInfo;
use crate::state::{Mark, Placeholder};

impl Photos {
    pub(crate) fn stage_marks(
        &mut self,
        index: usize,
        rating: Rating,
        label: Option<ColorLabel>,
        tagged: bool,
    ) {
        let Some(record) = self.records.get(index) else {
            return;
        };
        let tag_differs = record.tagged != tagged;
        self.mark(&[index], Mark::Rate(rating));
        self.mark(&[index], label.map_or(Mark::ClearLabel, Mark::Label));
        if tag_differs {
            self.mark(&[index], Mark::ToggleTag);
        }
    }

    pub(crate) fn stage_capture_time(&mut self, index: usize, time: NaiveDateTime) {
        if let Some(record) = self.records.get_mut(index) {
            record.capture_time = Some(time);
        }
    }

    pub(crate) fn stage_voice_memo(&mut self, index: usize, voice_memo: PathBuf) {
        if let Some(record) = self.records.get_mut(index) {
            record.voice_memo = Some(voice_memo);
        }
    }

    pub(crate) fn stage_copying(&mut self, index: usize) {
        self.show_placeholder(index, Placeholder::Copying);
    }

    pub(crate) fn stage_crop(&mut self, index: usize, crop: Crop) {
        if let Some(photo) = self.records.get(index).map(|record| record.id) {
            self.adopt_crop(photo, CropStatement::Cropped(crop));
        }
    }

    pub(crate) fn stage_shooting_info(&mut self, photo: ImageId) -> &mut ShootingInfo {
        self.shooting_info.entry(photo).or_default()
    }

    #[cfg(test)]
    pub(in crate::state) fn stage_awaited_readings(
        &mut self,
        facts_awaited: usize,
        marks_loaded: bool,
    ) {
        self.facts_awaited = facts_awaited;
        self.marks_loaded = marks_loaded;
    }
}
