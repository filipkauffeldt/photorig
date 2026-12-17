use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use photorig_core::MetadataFields;
use photorig_meta::Crop;

use super::State;
use crate::facts::CaptureFacts;
use crate::folder_identity::same_folder;
use crate::library::Item;
use crate::metadata::Marks;

const MOST_PHOTOS_KEPT: usize = 50_000;

#[derive(Debug, Clone)]
pub(super) struct PhotoReading {
    pub(super) file_size: u64,
    pub(super) facts: CaptureFacts,
    pub(super) marks: Marks,
    pub(super) fields: Option<MetadataFields>,
    pub(super) crop: Option<Crop>,
}

type PhotosByFileName = HashMap<OsString, Box<PhotoReading>>;

pub(super) struct FolderReadings {
    folder: PathBuf,
    read_at: SystemTime,
    photos_by_file_name: PhotosByFileName,
}

#[derive(Default)]
pub(super) struct SessionReadings {
    folders_least_recently_used_first: Vec<FolderReadings>,
}

impl SessionReadings {
    fn keep(&mut self, readings: FolderReadings) {
        self.forget(&readings.folder);
        self.folders_least_recently_used_first.push(readings);
        self.drop_least_recently_used_beyond(MOST_PHOTOS_KEPT);
    }

    fn take(&mut self, folder: &Path) -> Option<FolderReadings> {
        let folders = &mut self.folders_least_recently_used_first;
        let position = folders
            .iter()
            .position(|readings| same_folder(&readings.folder, folder))?;
        Some(folders.remove(position))
    }

    pub(super) fn forget(&mut self, folder: &Path) {
        self.folders_least_recently_used_first
            .retain(|readings| !same_folder(&readings.folder, folder));
    }

    fn drop_least_recently_used_beyond(&mut self, most_photos: usize) {
        while self.photo_count() > most_photos && self.folders_least_recently_used_first.len() > 1 {
            self.folders_least_recently_used_first.remove(0);
        }
    }

    fn photo_count(&self) -> usize {
        (self.folders_least_recently_used_first.iter())
            .map(|readings| readings.photos_by_file_name.len())
            .sum()
    }
}

pub(super) struct KnownReadings {
    pub(super) read_at: SystemTime,
    by_index: Vec<Option<Box<PhotoReading>>>,
}

impl KnownReadings {
    fn nothing() -> Self {
        Self {
            read_at: SystemTime::UNIX_EPOCH,
            by_index: Vec::new(),
        }
    }

    pub(super) fn knows(&self, index: usize) -> bool {
        self.by_index.get(index).is_some_and(Option::is_some)
    }

    pub(super) fn knows_nothing(&self) -> bool {
        self.by_index.iter().all(Option::is_none)
    }

    pub(super) fn readings(&self) -> impl Iterator<Item = (usize, &PhotoReading)> {
        (self.by_index.iter().enumerate())
            .filter_map(|(index, reading)| Some((index, reading.as_deref()?)))
    }

    fn readings_mut(&mut self) -> impl Iterator<Item = (usize, &mut PhotoReading)> {
        (self.by_index.iter_mut().enumerate())
            .filter_map(|(index, reading)| Some((index, reading.as_deref_mut()?)))
    }
}

impl State {
    pub(super) fn move_the_open_folder_readings_into_the_session(&mut self) {
        if self.listed_open_folders().is_none() || !self.has_read_every_photo() {
            return;
        }
        let read_at = self.folder.read_at;
        let mut photos_by_folder = self.move_readings_out_of_the_records();
        for folder in self.folder.members.clone() {
            let photos_by_file_name = photos_by_folder.remove(&folder).unwrap_or_default();
            self.session_readings.keep(FolderReadings {
                folder,
                read_at,
                photos_by_file_name,
            });
        }
    }

    pub(super) fn take_what_was_read_of(
        &mut self,
        folders: &[PathBuf],
        items: &[Item],
    ) -> KnownReadings {
        let readings: HashMap<PathBuf, FolderReadings> = (folders.iter())
            .filter_map(|folder| Some((folder.clone(), self.session_readings.take(folder)?)))
            .collect();
        match readings.is_empty() {
            true => KnownReadings::nothing(),
            false => readings_by_index(readings, items),
        }
    }

    pub(super) fn show_known_facts_and_marks(&mut self, known: &mut KnownReadings) {
        for (index, reading) in known.readings_mut() {
            let Some(record) = self.photos.records.get_mut(index) else {
                continue;
            };
            std::mem::take(&mut reading.facts).apply_to(record);
            record.file_size = reading.file_size;
            record.rating = reading.marks.rating;
            record.label = reading.marks.label;
            record.tagged = reading.marks.tagged;
            if let Some(orientation) = reading.marks.orientation {
                self.photos.orientations.insert(index, orientation);
            }
            if let Some(crop) = reading.crop {
                self.photos.crops.insert(record.id, crop);
            }
        }
    }

    pub(super) fn show_known_fields(&mut self, known: &mut KnownReadings) {
        for (index, reading) in known.readings_mut() {
            let (Some(record), Some(fields)) =
                (self.photos.records.get(index), reading.fields.take())
            else {
                continue;
            };
            self.metadata.note_scanned_fields(record.id, fields);
        }
    }

    fn move_readings_out_of_the_records(&mut self) -> HashMap<PathBuf, PhotosByFileName> {
        let records = std::mem::take(&mut self.photos.records);
        let mut photos_by_folder: HashMap<PathBuf, PhotosByFileName> = HashMap::new();
        for (index, record) in records.into_iter().enumerate() {
            if self.photos.placeholders.contains(index) {
                continue;
            }
            let (Some(folder), Some(file_name)) = (record.path.parent(), record.path.file_name())
            else {
                continue;
            };
            let (folder, file_name) = (folder.to_owned(), OsString::from(file_name));
            let reading = PhotoReading {
                file_size: record.file_size,
                marks: Marks {
                    rating: record.rating,
                    label: record.label,
                    tagged: record.tagged,
                    orientation: self.photos.orientations.get(&index).copied(),
                },
                fields: self.metadata.take_searchable_fields(record.id),
                crop: self.photos.crops.get(&record.id).copied(),
                facts: CaptureFacts::taken_from(record),
            };
            (photos_by_folder.entry(folder).or_default()).insert(file_name, Box::new(reading));
        }
        photos_by_folder
    }
}

fn readings_by_index(
    mut readings: HashMap<PathBuf, FolderReadings>,
    items: &[Item],
) -> KnownReadings {
    let read_at = (readings.values().map(|folder| folder.read_at))
        .min()
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut reading_of = |path: &Path| {
        let folder = readings.get_mut(path.parent()?)?;
        folder.photos_by_file_name.remove(path.file_name()?)
    };
    let by_index = (items.iter())
        .map(|item| match item {
            Item::File { path, .. } => reading_of(path),
            Item::Synthetic(_) => None,
        })
        .collect();
    KnownReadings { read_at, by_index }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readings_of(folder: &str, photo_count: usize) -> FolderReadings {
        let reading = PhotoReading {
            file_size: 1,
            facts: CaptureFacts::default(),
            marks: Marks::default(),
            fields: None,
            crop: None,
        };
        FolderReadings {
            folder: folder.into(),
            read_at: SystemTime::UNIX_EPOCH,
            photos_by_file_name: (0..photo_count)
                .map(|number| (format!("{number}.NEF").into(), Box::new(reading.clone())))
                .collect(),
        }
    }

    fn kept_folders(session: &SessionReadings) -> Vec<String> {
        (session.folders_least_recently_used_first.iter())
            .map(|readings| readings.folder.display().to_string())
            .collect()
    }

    #[test]
    fn drops_the_least_recently_used_folders_beyond_the_photo_limit() {
        let mut session = SessionReadings::default();
        session.keep(readings_of("a", 20_000));
        session.keep(readings_of("b", 20_000));
        session.keep(readings_of("c", 20_000));

        assert_eq!(kept_folders(&session), ["b", "c"]);
    }

    #[test]
    fn keeping_a_folder_again_makes_it_the_most_recently_used() {
        let mut session = SessionReadings::default();
        session.keep(readings_of("a", 20_000));
        session.keep(readings_of("b", 20_000));
        let a = session.take(Path::new("a")).unwrap();
        session.keep(a);
        session.keep(readings_of("c", 20_000));

        assert_eq!(kept_folders(&session), ["a", "c"]);
    }

    #[test]
    fn keeps_a_folder_larger_than_the_limit_while_it_is_the_latest() {
        let mut session = SessionReadings::default();
        session.keep(readings_of("a", 10));
        session.keep(readings_of("b", 60_000));

        assert_eq!(kept_folders(&session), ["b"]);
    }

    #[test]
    fn a_taken_folder_is_no_longer_kept() {
        let mut session = SessionReadings::default();
        session.keep(readings_of("a", 10));

        assert!(session.take(Path::new("a")).is_some());
        assert!(session.take(Path::new("a")).is_none());
    }
}
