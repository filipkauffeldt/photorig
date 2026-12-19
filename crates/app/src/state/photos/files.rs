use std::collections::HashMap;
use std::path::{Path, PathBuf};

use photorig_core::{ImageId, ImageRecord, Orientation};
use photorig_meta::Crop;

use super::{Photos, Placeholders, unculled_records};
use crate::file_ops::MovedFile;
use crate::library::Item;
use crate::loader::indices_of_files;

impl Photos {
    pub(in crate::state) fn replace_with(&mut self, items: &[Item], facts_awaited: usize) {
        self.list_afresh(items, facts_awaited);
        self.orientations.clear();
        self.crops.clear();
        self.shows_sample_content = false;
    }

    pub(in crate::state) fn relist(&mut self, items: &[Item]) {
        let orientations = self.orientations_by_path();
        let crops = self.crops_by_path();
        self.list_afresh(items, indices_of_files(items).len());
        self.orientations = self.orientations_of_relisted_photos(orientations);
        self.crops = self.crops_of_relisted_photos(crops);
    }

    pub(in crate::state) fn update_files(
        &mut self,
        index: usize,
        file_size: u64,
        item: &Item,
    ) -> bool {
        let Some(record) = self.records.get_mut(index) else {
            return false;
        };
        record.file_size = file_size;
        record.companion = item.companion();
        record.voice_memo = item.voice_memo();
        true
    }

    pub(in crate::state) fn rename_files(
        &mut self,
        index: usize,
        moves: &[MovedFile],
    ) -> Option<&ImageRecord> {
        let record = self.records.get_mut(index)?;
        record.path = renamed_path(moves, &record.path).unwrap_or_else(|| record.path.clone());
        record.companion = record
            .companion
            .as_ref()
            .and_then(|companion| renamed_path(moves, companion));
        record.voice_memo = record
            .voice_memo
            .as_ref()
            .and_then(|memo| renamed_path(moves, memo));
        Some(record)
    }

    pub(in crate::state) fn take_listed(
        &mut self,
    ) -> impl Iterator<Item = (ImageRecord, Option<Orientation>, Option<Crop>)> + '_ {
        let records = std::mem::take(&mut self.records);
        (records.into_iter().enumerate())
            .filter(|(index, _)| !self.placeholders.contains(*index))
            .map(|(index, record)| {
                let orientation = self.orientations.get(&index).copied();
                let crop = self.crops.get(&record.id).copied();
                (record, orientation, crop)
            })
    }

    fn list_afresh(&mut self, items: &[Item], facts_awaited: usize) {
        self.records = unculled_records(items);
        self.placeholders = Placeholders::default();
        self.forget_all_shooting_info();
        self.facts_awaited = facts_awaited;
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

fn renamed_path(moves: &[MovedFile], from: &Path) -> Option<PathBuf> {
    moves
        .iter()
        .find(|one| one.from == from)
        .map(|one| one.to.clone())
}
