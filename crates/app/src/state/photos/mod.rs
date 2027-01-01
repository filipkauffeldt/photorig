mod counts;
mod files;
mod invariants;
mod marks;
mod path_index;
mod placeholders;
mod preview_sizes;
mod readings;
#[cfg(test)]
mod shooting_info_tests;
mod staging;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_core::{
    CameraInfo, ImageId, ImageRecord, Orientation, Rating, is_heif_path, is_video_path,
};

pub(crate) use counts::LibraryCounts;
pub(in crate::state) use files::{follow_rename, follow_rename_of_optional, renames_by_origin};
pub(in crate::state) use marks::Shown;
use path_index::PathIndex;
pub(crate) use placeholders::{Placeholder, Placeholders};
use preview_sizes::PreviewSizes;

use crate::facts::synthetic_capture_facts;
use crate::held_crop::HeldCrop;
use crate::inbox::Inbox;
use crate::latest_request_worker::LatestRequestWorker;
use crate::library::{self, Item};
use crate::metadata::PhotoScan;
use crate::shooting_info::{
    ShootingInfo, ShootingInfoRead, ShootingInfoRequest, shooting_info_worker,
};
use crate::work_gate::WorkGate;

pub(crate) struct Photos {
    records: Vec<ImageRecord>,
    placeholders: Placeholders,
    paths: PathIndex,
    counts: LibraryCounts,
    counts_stale: bool,
    orientations: HashMap<usize, Orientation>,
    crops: HashMap<ImageId, HeldCrop>,
    shooting_info: HashMap<ImageId, ShootingInfo>,
    partly_known_shooting_info: HashSet<ImageId>,
    shooting_info_generation: u64,
    shooting_info_reads: Inbox<ShootingInfoRead>,
    shooting_info_worker: LatestRequestWorker<ShootingInfoRequest>,
    reread_since_listed: HashSet<usize>,
    shifted_since_listed: HashSet<ImageId>,
    scan: Option<PhotoScan>,
    pub(crate) scan_gate: WorkGate,
    every_photo_is_read: bool,
    unread_count: usize,
    shows_sample_content: bool,
    preview_sizes: PreviewSizes,
}

impl Photos {
    pub(super) fn listing(items: &[Item]) -> Self {
        let shooting_info_reads = Inbox::default();
        let mut photos = Self {
            records: unculled_records(items),
            placeholders: Placeholders::default(),
            paths: PathIndex::default(),
            counts: LibraryCounts::default(),
            counts_stale: false,
            orientations: HashMap::new(),
            crops: HashMap::new(),
            shooting_info: HashMap::new(),
            partly_known_shooting_info: HashSet::new(),
            shooting_info_generation: 0,
            shooting_info_worker: shooting_info_worker(shooting_info_reads.post()),
            shooting_info_reads,
            reread_since_listed: HashSet::new(),
            shifted_since_listed: HashSet::new(),
            scan: None,
            scan_gate: WorkGate::default(),
            every_photo_is_read: true,
            unread_count: 0,
            shows_sample_content: false,
            preview_sizes: PreviewSizes::default(),
        };
        photos.index_every_path();
        photos
    }

    pub(crate) fn records(&self) -> &[ImageRecord] {
        &self.records
    }

    pub(crate) fn record(&self, index: usize) -> Option<&ImageRecord> {
        self.records.get(index)
    }

    pub(crate) fn is_video(&self, index: usize) -> bool {
        self.record(index)
            .is_some_and(|record| is_video_path(&record.path))
    }

    pub(crate) fn is_heif(&self, index: usize) -> bool {
        self.record(index)
            .is_some_and(|record| is_heif_path(&record.path))
    }

    pub(crate) fn has_no_full_picture(&self, index: usize) -> bool {
        self.record(index)
            .is_some_and(|record| library::has_no_full_picture(&record.path))
    }

    pub(crate) fn holds_a_video_among(&self, indices: impl IntoIterator<Item = usize>) -> bool {
        indices.into_iter().any(|index| self.is_video(index))
    }

    pub(crate) fn placeholders(&self) -> &Placeholders {
        &self.placeholders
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

    pub(super) fn is_withdrawn(&self, photo: ImageId) -> bool {
        self.placeholders.is_withdrawn(photo.0 as usize)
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
        self.paths.first_at(path)
    }

    pub(super) fn indices_with_any_of_the_files(&self, files: &HashSet<PathBuf>) -> Vec<usize> {
        (self.records.iter().enumerate())
            .filter(|(_, record)| {
                files.contains(&record.path)
                    || (record.companion.as_ref()).is_some_and(|jpeg| files.contains(jpeg))
            })
            .map(|(index, _)| index)
            .collect()
    }

    pub(super) fn indices_of_listed_photos_by_path(&self) -> HashMap<&Path, usize> {
        (self.records.iter().enumerate())
            .filter(|(index, _)| !self.placeholders.contains(*index))
            .map(|(index, record)| (record.path.as_path(), index))
            .collect()
    }

    pub(super) fn indices_of_listed_paths<'path>(
        &self,
        paths: impl IntoIterator<Item = &'path Path>,
    ) -> Vec<usize> {
        let index_of_path = self.indices_of_listed_photos_by_path();
        (paths.into_iter())
            .filter_map(|path| index_of_path.get(path).copied())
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

    pub(super) fn append(&mut self, mut record: ImageRecord) -> usize {
        let index = self.records.len();
        record.id = ImageId(index as u64);
        self.records.push(record);
        self.index_path(index);
        index
    }

    pub(super) fn show_placeholder(&mut self, index: usize, placeholder: Placeholder) {
        self.unindex_path(index);
        self.placeholders.set(index, placeholder);
    }

    pub(super) fn withdraw(&mut self, index: usize) {
        self.show_placeholder(index, Placeholder::Withdrawn);
    }

    pub(super) fn fill_placeholder(
        &mut self,
        index: usize,
        landed: ImageRecord,
    ) -> Option<(ImageId, PathBuf)> {
        self.unindex_path(index);
        self.placeholders.remove(index);
        let record = self.records.get_mut(index)?;
        *record = ImageRecord {
            id: record.id,
            tagged: record.tagged,
            rating: record.rating,
            label: record.label,
            ..landed
        };
        let filled = (record.id, record.path.clone());
        self.index_path(index);
        Some(filled)
    }

    fn index_every_path(&mut self) {
        self.paths = PathIndex::default();
        for index in 0..self.records.len() {
            self.index_path(index);
        }
    }

    fn index_path(&mut self, index: usize) {
        if let Some(record) = self.records.get(index)
            && !self.placeholders.contains(index)
        {
            self.paths.insert(&record.path, index);
        }
    }

    fn unindex_path(&mut self, index: usize) {
        if let Some(record) = self.records.get(index)
            && !self.placeholders.contains(index)
        {
            self.paths.remove(&record.path, index);
        }
    }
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
        rating: Rating::default(),
        label: None,
        shooting: Default::default(),
    };
    if let Item::Synthetic(number) = item {
        synthetic_capture_facts(*number).apply_to(&mut record);
    }
    record
}

fn unculled_records(items: &[Item]) -> Vec<ImageRecord> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| unculled_record(index, item))
        .collect()
}
