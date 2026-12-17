mod counts;
mod marks;
mod placeholders;
mod readings;
mod relisting;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_core::{CameraInfo, ImageId, ImageRecord, Orientation, Rating};
use photorig_meta::Crop;

pub(crate) use counts::LibraryCounts;
pub(crate) use placeholders::{Placeholder, Placeholders};

use crate::facts::synthetic_capture_facts;
use crate::library::{self, Item};
use crate::metadata::MarkScan;
use crate::shooting_info::ShootingInfo;

pub(crate) struct Photos {
    pub(crate) records: Vec<ImageRecord>,
    pub(crate) placeholders: Placeholders,
    pub(crate) counts: LibraryCounts,
    pub(crate) counts_stale: bool,
    pub(crate) orientations: HashMap<usize, Orientation>,
    pub(crate) crops: HashMap<ImageId, Crop>,
    pub(crate) shooting_info: HashMap<ImageId, ShootingInfo>,
    pub(crate) facts_awaited: usize,
    pub(crate) mark_scan: Option<MarkScan>,
    pub(crate) marks_loaded: bool,
    pub(crate) shows_sample_content: bool,
}

impl Photos {
    pub(super) fn listing(items: &[Item]) -> Self {
        Self {
            records: unculled_records(items),
            placeholders: Placeholders::default(),
            counts: LibraryCounts::default(),
            counts_stale: false,
            orientations: HashMap::new(),
            crops: HashMap::new(),
            shooting_info: HashMap::new(),
            facts_awaited: 0,
            mark_scan: None,
            marks_loaded: true,
            shows_sample_content: false,
        }
    }

    pub(crate) fn image_count(&self) -> usize {
        self.records.len()
    }

    pub(crate) fn image_name(&self, index: usize) -> String {
        self.records
            .get(index)
            .map(|record| library::file_name(&record.path))
            .unwrap_or_default()
    }

    pub(crate) fn photo_count(&self) -> usize {
        self.image_count() - self.placeholders.withdrawn_count()
    }

    pub(crate) fn has_photos(&self) -> bool {
        self.photo_count() > 0
    }

    pub(super) fn record_of(&self, photo: ImageId) -> Option<&ImageRecord> {
        let at_its_ingest_position = self.records.get(photo.0 as usize);
        at_its_ingest_position.filter(|record| record.id == photo)
    }

    pub(super) fn indices_of(&self, photos: impl Iterator<Item = ImageId>) -> Vec<usize> {
        photos
            .filter_map(|photo| {
                let index = usize::try_from(photo.0).ok()?;
                let record = self.records.get(index)?;
                (record.id == photo).then_some(index)
            })
            .collect()
    }

    pub(super) fn index_of_path(&self, path: &Path) -> Option<usize> {
        (0..self.records.len())
            .find(|&index| !self.placeholders.contains(index) && self.records[index].path == path)
    }

    pub(super) fn indices_of_listed_photos_by_path(&self) -> HashMap<&Path, usize> {
        (self.records.iter().enumerate())
            .filter(|(index, _)| !self.placeholders.contains(*index))
            .map(|(index, record)| (record.path.as_path(), index))
            .collect()
    }

    pub(super) fn paths_of_listed_photos(&self) -> HashSet<PathBuf> {
        (self.indices_of_listed_photos_by_path().into_keys())
            .map(Path::to_owned)
            .collect()
    }

    pub(super) fn sizes_of_listed_photos_by_path(&self) -> HashMap<PathBuf, u64> {
        self.indices_of_listed_photos_by_path()
            .into_iter()
            .filter_map(|(path, index)| Some((path.to_owned(), self.records.get(index)?.file_size)))
            .collect()
    }
}

pub(super) fn unculled_records(items: &[Item]) -> Vec<ImageRecord> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| unculled_record(index, item))
        .collect()
}

pub(super) fn unculled_record(index: usize, item: &Item) -> ImageRecord {
    let mut record = ImageRecord {
        id: ImageId(index as u64),
        path: item.path(),
        companion: item.companion(),
        voice_memo: item.voice_memo(),
        source: None,
        capture_time: None,
        camera: CameraInfo::default(),
        orientation: Orientation::Normal,
        file_size: 0,
        tagged: false,
        rating: Rating(0),
        label: None,
        shooting: Default::default(),
    };
    if let Item::Synthetic(number) = item {
        synthetic_capture_facts(*number).apply_to(&mut record);
    }
    record
}
