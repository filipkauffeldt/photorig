use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_core::{ImageId, ImageRecord, Orientation};

use super::{PathIndex, Photos, Placeholders, unculled_records};
use crate::file_ops::MovedFile;
use crate::held_crop::HeldCrop;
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
        renames: &HashMap<&Path, &Path>,
    ) -> Option<&ImageRecord> {
        self.unindex_path(index);
        let record = self.records.get_mut(index)?;
        let mut renamed = follow_rename(renames, &mut record.path);
        renamed |= follow_rename_of_optional(renames, &mut record.companion);
        renamed |= follow_rename_of_optional(renames, &mut record.voice_memo);
        self.index_path(index);
        self.records.get(index).filter(|_| renamed)
    }

    pub(in crate::state) fn without_trashed_companions(
        &mut self,
        index: usize,
        trashed: &HashSet<&Path>,
    ) -> Option<&ImageRecord> {
        let record = self.records.get_mut(index)?;
        let mut dropped = drop_if_trashed(trashed, &mut record.companion);
        dropped |= drop_if_trashed(trashed, &mut record.voice_memo);
        dropped.then_some(&*record)
    }

    pub(in crate::state) fn take_listed(
        &mut self,
    ) -> impl Iterator<Item = (ImageRecord, Option<Orientation>, HeldCrop)> + '_ {
        let records = std::mem::take(&mut self.records);
        self.paths = PathIndex::default();
        (records.into_iter().enumerate())
            .filter(|(index, _)| !self.placeholders.contains(*index))
            .map(|(index, record)| {
                let orientation = self.orientations.get(&index).copied();
                let crop = self.crops.get(&record.id).copied().unwrap_or_default();
                (record, orientation, crop)
            })
    }

    fn list_afresh(&mut self, items: &[Item], facts_awaited: usize) {
        self.records = unculled_records(items);
        self.placeholders = Placeholders::default();
        self.index_every_path();
        self.forget_all_shooting_info();
        self.facts_awaited = facts_awaited;
        self.reread_since_listed.clear();
        self.shifted_since_listed.clear();
    }

    fn orientations_by_path(&self) -> HashMap<PathBuf, Orientation> {
        (self.orientations.iter())
            .filter_map(|(&index, &orientation)| {
                let record = self.records.get(index)?;
                Some((record.path.clone(), orientation))
            })
            .collect()
    }

    fn crops_by_path(&self) -> HashMap<PathBuf, HeldCrop> {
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
        remembered: HashMap<PathBuf, HeldCrop>,
    ) -> HashMap<ImageId, HeldCrop> {
        (self.records.iter())
            .filter_map(|record| {
                let crop = remembered.get(&record.path)?;
                Some((record.id, *crop))
            })
            .collect()
    }
}

pub(in crate::state) fn renames_by_origin(moves: &[MovedFile]) -> HashMap<&Path, &Path> {
    moves
        .iter()
        .map(|one| (one.from.as_path(), one.to.as_path()))
        .collect()
}

pub(in crate::state) fn follow_rename(renames: &HashMap<&Path, &Path>, path: &mut PathBuf) -> bool {
    let Some(&renamed) = renames.get(path.as_path()) else {
        return false;
    };
    *path = renamed.to_owned();
    true
}

pub(in crate::state) fn follow_rename_of_optional(
    renames: &HashMap<&Path, &Path>,
    path: &mut Option<PathBuf>,
) -> bool {
    path.as_mut()
        .is_some_and(|path| follow_rename(renames, path))
}

fn drop_if_trashed(trashed: &HashSet<&Path>, path: &mut Option<PathBuf>) -> bool {
    let is_trashed = path.as_deref().is_some_and(|path| trashed.contains(path));
    if is_trashed {
        *path = None;
    }
    is_trashed
}

#[cfg(test)]
mod tests {
    use photorig_meta::{Crop, CropStatement};

    use super::*;
    use crate::state::Placeholder;
    use crate::state::photos::unculled_record;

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
    fn a_renamed_photo_is_found_by_its_new_path_at_once() {
        let mut photos = Photos::listing(&[photo_with_companions("a")]);
        let moves = [move_of("/shoot/a.NEF", "/shoot/final.NEF")];

        photos.rename_files(0, &renames_by_origin(&moves));

        assert_eq!(photos.index_of_path(Path::new("/shoot/final.NEF")), Some(0));
        assert_eq!(photos.index_of_path(Path::new("/shoot/a.NEF")), None);
    }

    #[test]
    fn a_filled_placeholder_is_found_by_the_path_that_landed() {
        let mut photos = Photos::listing(&[photo_with_companions("on-the-card")]);
        photos.show_placeholder(0, Placeholder::Copying);
        assert_eq!(
            photos.index_of_path(Path::new("/shoot/on-the-card.NEF")),
            None
        );
        let landed = unculled_record(0, &photo_with_companions("landed"));

        photos.fill_placeholder(0, landed);

        assert_eq!(
            photos.index_of_path(Path::new("/shoot/landed.NEF")),
            Some(0)
        );
    }

    #[test]
    fn a_removed_crop_and_the_cameras_framing_follow_their_photo_through_a_relisting() {
        let [a, b] = ["a", "b"].map(photo_with_companions);
        let mut photos = Photos::listing(std::slice::from_ref(&b));
        let framing = Crop {
            left: 0.2,
            top: 0.1,
            right: 0.8,
            bottom: 0.9,
            angle_degrees: 0.0,
        };
        let photo = photos.records()[0].id;
        photos.adopt_camera_crop(photo, Some(framing));
        photos.adopt_crop(photo, CropStatement::NoCrop);

        photos.relist(&[a, b]);

        let held = photos.held_crop_of(1);
        assert_eq!(
            (held.stated, held.camera),
            (CropStatement::NoCrop, Some(framing))
        );
        assert_eq!(photos.crop_of(0), None);
    }

    #[test]
    fn a_photo_with_no_crop_to_speak_of_takes_no_room() {
        let mut photos = Photos::listing(&[photo_with_companions("a")]);
        let photo = photos.records()[0].id;
        photos.adopt_camera_crop(photo, None);
        photos.adopt_crop(photo, CropStatement::NoCrop);

        photos.adopt_crop(photo, CropStatement::Unstated);

        assert!(photos.crops.is_empty());
    }

    #[test]
    fn of_two_photos_listed_at_one_path_the_one_left_is_still_found() {
        let mut photos = Photos::listing(&[photo_with_companions("a"), photo_with_companions("b")]);
        let moves = [move_of("/shoot/b.NEF", "/shoot/a.NEF")];
        photos.rename_files(1, &renames_by_origin(&moves));
        assert_eq!(photos.index_of_path(Path::new("/shoot/a.NEF")), Some(0));

        photos.withdraw(0);

        assert_eq!(photos.index_of_path(Path::new("/shoot/a.NEF")), Some(1));
    }

    #[test]
    fn renaming_one_photo_leaves_the_companions_of_the_others_alone() {
        let mut photos = Photos::listing(&[photo_with_companions("a"), photo_with_companions("b")]);

        let moves = [move_of("/shoot/b.NEF", "/shoot/c.NEF")];
        let renamed = photos.rename_files(0, &renames_by_origin(&moves));

        assert!(renamed.is_none());

        let untouched = photos.record(0).unwrap();
        assert_eq!(untouched.companion, Some(PathBuf::from("/shoot/a.jpg")));
        assert_eq!(untouched.voice_memo, Some(PathBuf::from("/shoot/a.WAV")));
    }

    #[test]
    fn a_photo_loses_only_the_companions_that_were_trashed() {
        let mut photos = Photos::listing(&[photo_with_companions("a")]);
        let trashed = HashSet::from([Path::new("/shoot/a.jpg")]);

        let record = photos.without_trashed_companions(0, &trashed).unwrap();

        assert_eq!(record.companion, None);
        assert_eq!(record.voice_memo, Some(PathBuf::from("/shoot/a.WAV")));
    }

    #[test]
    fn a_photo_none_of_whose_companions_were_trashed_is_left_as_it_is() {
        let mut photos = Photos::listing(&[photo_with_companions("a")]);

        let record = photos.without_trashed_companions(0, &HashSet::new());

        assert!(record.is_none());
    }

    #[test]
    fn renaming_a_photo_follows_its_companions_to_the_new_name() {
        let mut photos = Photos::listing(&[photo_with_companions("a")]);
        let moves = [
            move_of("/shoot/a.NEF", "/shoot/final.NEF"),
            move_of("/shoot/a.jpg", "/shoot/final.jpg"),
            move_of("/shoot/a.WAV", "/shoot/final.WAV"),
        ];

        let renamed = photos.rename_files(0, &renames_by_origin(&moves)).unwrap();

        assert_eq!(renamed.path, PathBuf::from("/shoot/final.NEF"));
        assert_eq!(renamed.companion, Some(PathBuf::from("/shoot/final.jpg")));
        assert_eq!(renamed.voice_memo, Some(PathBuf::from("/shoot/final.WAV")));
    }
}
