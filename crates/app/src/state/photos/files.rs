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
        record.path = renamed_or_unchanged(moves, record.path.clone());
        record.companion = record
            .companion
            .take()
            .map(|companion| renamed_or_unchanged(moves, companion));
        record.voice_memo = record
            .voice_memo
            .take()
            .map(|memo| renamed_or_unchanged(moves, memo));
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

fn renamed_or_unchanged(moves: &[MovedFile], path: PathBuf) -> PathBuf {
    match moves.iter().find(|one| one.from == path) {
        Some(one) => one.to.clone(),
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo_with_companions(base: &str) -> Item {
        Item::File {
            path: PathBuf::from(format!("/shoot/{base}.NEF")),
            companion: Some(PathBuf::from(format!("/shoot/{base}.jpg"))),
            voice_memo: Some(PathBuf::from(format!("/shoot/{base}.WAV"))),
        }
    }

    fn move_of(from: &str, to: &str) -> MovedFile {
        MovedFile {
            from: PathBuf::from(from),
            to: PathBuf::from(to),
        }
    }

    #[test]
    fn renaming_one_photo_leaves_the_companions_of_the_others_alone() {
        let mut photos = Photos::listing(&[photo_with_companions("a"), photo_with_companions("b")]);

        photos.rename_files(0, &[move_of("/shoot/b.NEF", "/shoot/c.NEF")]);

        let untouched = photos.record(0).unwrap();
        assert_eq!(untouched.companion, Some(PathBuf::from("/shoot/a.jpg")));
        assert_eq!(untouched.voice_memo, Some(PathBuf::from("/shoot/a.WAV")));
    }

    #[test]
    fn renaming_a_photo_follows_its_companions_to_the_new_name() {
        let mut photos = Photos::listing(&[photo_with_companions("a")]);
        let moves = [
            move_of("/shoot/a.NEF", "/shoot/final.NEF"),
            move_of("/shoot/a.jpg", "/shoot/final.jpg"),
            move_of("/shoot/a.WAV", "/shoot/final.WAV"),
        ];

        let renamed = photos.rename_files(0, &moves).unwrap();

        assert_eq!(renamed.path, PathBuf::from("/shoot/final.NEF"));
        assert_eq!(renamed.companion, Some(PathBuf::from("/shoot/final.jpg")));
        assert_eq!(renamed.voice_memo, Some(PathBuf::from("/shoot/final.WAV")));
    }
}
