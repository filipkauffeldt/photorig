use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use photorig_core::MetadataFields;

use super::super::State;
use super::FolderList;
use crate::facts::CaptureFacts;
use crate::folder_identity::same_folder;
use crate::held_crop::HeldCrop;
use crate::library::Item;
use crate::loader::KnownCaptureTimes;
use crate::metadata::Marks;

const MOST_PHOTOS_KEPT: usize = 50_000;

#[derive(Debug, Clone)]
pub(crate) struct PhotoReading {
    pub(in crate::state) file_size: u64,
    pub(in crate::state) facts: CaptureFacts,
    pub(in crate::state) marks: Option<Marks>,
    pub(in crate::state) fields: Option<MetadataFields>,
    pub(in crate::state) crop: HeldCrop,
}

type PhotosByFileName = HashMap<OsString, Box<PhotoReading>>;

pub(in crate::state) struct FolderReadings {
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

    pub(super) fn capture_times_of(&self, folder: &Path) -> KnownCaptureTimes {
        let Some(readings) = (self.folders_least_recently_used_first.iter())
            .find(|readings| same_folder(&readings.folder, folder))
        else {
            return KnownCaptureTimes::default();
        };
        let capture_times = (readings.photos_by_file_name.iter())
            .map(|(file_name, reading)| (file_name.clone(), reading.facts.capture_time))
            .collect();
        Arc::new(capture_times)
    }

    pub(in crate::state) fn forget(&mut self, folder: &Path) {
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

pub(crate) struct KnownReadings {
    pub(in crate::state) read_at: SystemTime,
    by_index: Vec<Option<Box<PhotoReading>>>,
}

impl KnownReadings {
    fn nothing() -> Self {
        Self {
            read_at: SystemTime::UNIX_EPOCH,
            by_index: Vec::new(),
        }
    }

    pub(in crate::state) fn knows_facts_of(&self, index: usize) -> bool {
        self.reading_at(index).is_some()
    }

    pub(in crate::state) fn knows_marks_of(&self, index: usize) -> bool {
        (self.reading_at(index)).is_some_and(|reading| reading.marks.is_some())
    }

    fn reading_at(&self, index: usize) -> Option<&PhotoReading> {
        self.by_index.get(index)?.as_deref()
    }

    pub(in crate::state) fn knows_nothing(&self) -> bool {
        self.by_index.iter().all(Option::is_none)
    }

    pub(in crate::state) fn readings(&self) -> impl Iterator<Item = (usize, &PhotoReading)> {
        (self.by_index.iter().enumerate())
            .filter_map(|(index, reading)| Some((index, reading.as_deref()?)))
    }

    pub(in crate::state) fn readings_mut(
        &mut self,
    ) -> impl Iterator<Item = (usize, &mut PhotoReading)> {
        (self.by_index.iter_mut().enumerate())
            .filter_map(|(index, reading)| Some((index, reading.as_deref_mut()?)))
    }
}

impl FolderList {
    fn keep_readings_of(
        &mut self,
        folder: PathBuf,
        read_at: SystemTime,
        photos_by_file_name: PhotosByFileName,
    ) {
        self.session_readings.keep(FolderReadings {
            folder,
            read_at,
            photos_by_file_name,
        });
    }

    fn take_readings_of(&mut self, folders: &[PathBuf]) -> HashMap<PathBuf, FolderReadings> {
        (folders.iter())
            .filter_map(|folder| Some((folder.clone(), self.session_readings.take(folder)?)))
            .collect()
    }

    pub(in crate::state) fn take_what_was_read_of(
        &mut self,
        folders: &[PathBuf],
        items: &[Item],
    ) -> KnownReadings {
        let readings = self.take_readings_of(folders);
        match readings.is_empty() {
            true => KnownReadings::nothing(),
            false => readings_by_index(readings, items),
        }
    }

    pub(in crate::state) fn forget_the_readings_of(&mut self, folder: &Path) {
        self.session_readings.forget(folder);
    }
}

impl State {
    pub(in crate::state) fn move_the_open_folder_readings_into_the_session(&mut self) {
        if self.listed_open_folders().is_none() || !self.photos.has_read_every_capture_fact() {
            return;
        }
        let read_at = self.folder.read_at;
        let mut photos_by_folder = self.move_readings_out_of_the_records();
        for folder in self.folder.members.clone() {
            let photos_by_file_name = photos_by_folder.remove(&folder).unwrap_or_default();
            self.folder_list
                .keep_readings_of(folder, read_at, photos_by_file_name);
        }
    }

    pub(in crate::state) fn show_known_fields(&mut self, known: &mut KnownReadings) {
        for (index, reading) in known.readings_mut() {
            let (Some(record), Some(fields)) = (self.photos.record(index), reading.fields.take())
            else {
                continue;
            };
            self.metadata.note_scanned_fields(record.id, fields);
        }
    }

    fn move_readings_out_of_the_records(&mut self) -> HashMap<PathBuf, PhotosByFileName> {
        let mut photos_by_folder: HashMap<PathBuf, PhotosByFileName> = HashMap::new();
        for (record, orientation, crop) in self.photos.take_listed() {
            let (Some(folder), Some(file_name)) = (record.path.parent(), record.path.file_name())
            else {
                continue;
            };
            let (folder, file_name) = (folder.to_owned(), OsString::from(file_name));
            let marks_are_read = !self.metadata.awaits_a_scan_of(record.id);
            let reading = PhotoReading {
                file_size: record.file_size,
                marks: marks_are_read.then_some(Marks {
                    rating: record.rating,
                    label: record.label,
                    tagged: record.tagged,
                    orientation,
                }),
                fields: self.metadata.take_searchable_fields(record.id),
                crop,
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
    use std::ffi::OsStr;

    use super::*;

    fn readings_of(folder: &str, photo_count: usize) -> FolderReadings {
        let reading = PhotoReading {
            file_size: 1,
            facts: CaptureFacts::default(),
            marks: Some(Marks::default()),
            fields: None,
            crop: HeldCrop::default(),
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
    fn reports_the_capture_times_of_a_kept_folder_without_taking_it() {
        let mut session = SessionReadings::default();
        let mut readings = readings_of("a", 2);
        let taken = chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
            .and_then(|date| date.and_hms_opt(10, 0, 0));
        (readings.photos_by_file_name.get_mut(OsStr::new("1.NEF")))
            .unwrap()
            .facts
            .capture_time = taken;
        session.keep(readings);

        let capture_times = session.capture_times_of(Path::new("a"));

        assert_eq!(capture_times.len(), 2);
        assert_eq!(capture_times.get(OsStr::new("1.NEF")), Some(&taken));
        assert_eq!(capture_times.get(OsStr::new("0.NEF")), Some(&None));
        assert!(session.take(Path::new("a")).is_some());
    }

    #[test]
    fn knows_no_capture_times_of_a_folder_it_does_not_keep() {
        let session = SessionReadings::default();

        assert!(session.capture_times_of(Path::new("a")).is_empty());
    }

    #[test]
    fn a_taken_folder_is_no_longer_kept() {
        let mut session = SessionReadings::default();
        session.keep(readings_of("a", 10));

        assert!(session.take(Path::new("a")).is_some());
        assert!(session.take(Path::new("a")).is_none());
    }
}
