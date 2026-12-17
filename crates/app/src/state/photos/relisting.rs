use std::collections::HashMap;
use std::path::PathBuf;

use photorig_core::{ImageId, Orientation};
use photorig_meta::Crop;

use super::Photos;

pub(in crate::state) struct RememberedEdits {
    orientations: HashMap<PathBuf, Orientation>,
    crops: HashMap<PathBuf, Crop>,
}

impl Photos {
    pub(in crate::state) fn remember_edits_by_path(&self) -> RememberedEdits {
        RememberedEdits {
            orientations: self.orientations_by_path(),
            crops: self.crops_by_path(),
        }
    }

    fn orientations_by_path(&self) -> HashMap<PathBuf, Orientation> {
        (self.orientations.iter())
            .filter_map(|(&index, &orientation)| {
                let record = self.records.get(index)?;
                Some((record.path.clone(), orientation))
            })
            .collect()
    }

    fn crops_by_path(&self) -> HashMap<PathBuf, Crop> {
        (self.records.iter())
            .filter_map(|record| {
                let crop = self.crops.get(&record.id)?;
                Some((record.path.clone(), *crop))
            })
            .collect()
    }

    pub(in crate::state) fn reattach_edits_to_relisted_photos(&mut self, edits: RememberedEdits) {
        self.orientations = self.orientations_of_relisted_photos(edits.orientations);
        self.crops = self.crops_of_relisted_photos(edits.crops);
    }

    fn orientations_of_relisted_photos(
        &self,
        remembered: HashMap<PathBuf, Orientation>,
    ) -> HashMap<usize, Orientation> {
        (self.records.iter().enumerate())
            .filter_map(|(index, record)| {
                let orientation = remembered.get(&record.path)?;
                Some((index, *orientation))
            })
            .collect()
    }

    fn crops_of_relisted_photos(
        &self,
        remembered: HashMap<PathBuf, Crop>,
    ) -> HashMap<ImageId, Crop> {
        (self.records.iter())
            .filter_map(|record| {
                let crop = remembered.get(&record.path)?;
                Some((record.id, *crop))
            })
            .collect()
    }
}
