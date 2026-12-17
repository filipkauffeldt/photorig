use photorig_core::{ImageId, ImageRecord};
use photorig_meta::Crop;

use super::Photos;
use crate::shooting_info::ShootingInfo;
use crate::state::Placeholder;

impl Photos {
    pub(crate) fn stage_records(&mut self) -> &mut [ImageRecord] {
        &mut self.records
    }

    pub(crate) fn stage_copying(&mut self, index: usize) {
        self.show_placeholder(index, Placeholder::Copying);
    }

    pub(crate) fn stage_crop(&mut self, index: usize, crop: Crop) {
        if let Some(record) = self.records.get(index) {
            self.crops.insert(record.id, crop);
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
