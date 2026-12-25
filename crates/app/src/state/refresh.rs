use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rune::Tx;

use super::{Photos, State, ViewMode, unculled_record};
use crate::error::AppError;
use crate::facts::{CaptureFacts, read_capture_facts};
use crate::inbox::{Inbox, Post};
use crate::library::{self, FilesNotShown, Item};
use crate::metadata::{Marks, ScannedPhoto, UnsavedChanges, scan_sidecar};
use crate::theme::size;

const COARSEST_FILE_TIME: Duration = Duration::from_secs(2);

struct Rescan {
    listed_at: SystemTime,
    photos: Vec<RescannedPhoto>,
    files_not_shown: FilesNotShown,
}

pub(super) struct RescannedPhoto {
    item: Item,
    size: u64,
    reread: Option<Reread>,
}

struct Reread {
    facts: CaptureFacts,
    scanned: Option<ScannedPhoto>,
}

#[derive(Clone, Copy)]
pub(super) enum MarksAfterReread {
    ReadFromFile,
    KeepWhatIsShown(Marks),
}

impl MarksAfterReread {
    pub(super) fn keeping_edits(shown_now: Option<Marks>, shown_before: Marks) -> Self {
        match shown_now {
            Some(shown) if shown != shown_before => Self::KeepWhatIsShown(shown),
            _ => Self::ReadFromFile,
        }
    }
}

impl RescannedPhoto {
    pub(super) fn path(&self) -> PathBuf {
        self.item.path()
    }

    pub(super) fn was_read_again(&self) -> bool {
        self.reread.is_some()
    }
}

struct RefreshMessage {
    token: u64,
    result: Result<Rescan, AppError>,
}

struct FileStamp {
    size: u64,
    latest_modification: Option<SystemTime>,
}

#[derive(Default)]
pub(crate) struct Refresh {
    inbox: Inbox<RefreshMessage>,
    running: Option<u64>,
    started: u64,
    turns: u32,
    turned_at: Option<Instant>,
    marks_shown_when_started: HashMap<PathBuf, Marks>,
    paths_listed_when_started: HashSet<PathBuf>,
}

impl Refresh {
    pub(crate) fn wake_through(&self, waker: rune::Waker) {
        self.inbox.wake_through(waker);
    }

    fn begin(&mut self) -> (u64, Post<RefreshMessage>) {
        self.started += 1;
        self.turns += 1;
        self.turned_at = Some(Instant::now());
        self.running = Some(self.started);
        (self.started, self.inbox.post())
    }

    pub(super) fn cancel(&mut self) {
        self.running = None;
        self.marks_shown_when_started.clear();
        self.paths_listed_when_started.clear();
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn turns(&self) -> u32 {
        self.turns
    }

    pub(crate) fn turn_is_playing(&self) -> bool {
        self.turned_at
            .is_some_and(|turned_at| turned_at.elapsed().as_secs_f32() < size::REFRESH_TURN_SECONDS)
    }

    fn finish(&mut self, token: u64) -> bool {
        let is_the_running_one = self.running == Some(token);
        if is_the_running_one {
            self.running = None;
        }
        is_the_running_one
    }
}

impl State {
    pub(crate) fn refresh_folder(&mut self) {
        if self.folder.members.is_empty() || self.refresh.is_running() {
            return;
        }
        self.commit_open_field();
        match self.holds.photos_are_held() {
            true => self.holds.postpone_the_refresh(),
            false => self.rescan_in_background(),
        }
    }

    pub(super) fn rescan_in_background(&mut self) {
        if self.folder.members.is_empty() || self.refresh.is_running() {
            return;
        }
        let folders = self.folder.members.clone();
        let saves_flushed = self.metadata.fence_saves();
        let known_sizes = self.photos.sizes_of_listed_photos_by_path();
        let read_at = self.folder.read_at;
        let unsaved = self.metadata.unsaved();
        let (token, post) = self.refresh.begin();
        self.remember_what_is_shown_as_the_refresh_starts();
        let spawned = std::thread::Builder::new()
            .name("folder-refresh".into())
            .spawn(move || {
                saves_flushed.wait();
                let result = rescan_folders(&folders, &known_sizes, read_at, &unsaved);
                post.send(RefreshMessage { token, result });
            });
        if let Err(source) = spawned {
            self.refresh.cancel();
            self.notices.report_problem(
                "Cannot refresh folder",
                &AppError::SpawnWorkerThread { source },
            );
        }
    }

    pub(crate) fn apply_refresh_messages(&mut self, transaction: &mut Tx) -> bool {
        let messages = self.refresh.inbox.take();
        let received_any = !messages.is_empty();
        for message in messages {
            if self.refresh.finish(message.token) {
                self.finish_refresh(message.result, transaction);
            }
        }
        received_any
    }

    fn finish_refresh(&mut self, result: Result<Rescan, AppError>, transaction: &mut Tx) {
        match result {
            Ok(rescan) => self.show_rescan(rescan, transaction),
            Err(error) => {
                self.check_the_listed_folders(transaction);
                self.notices.report_problem("Cannot refresh folder", &error);
            }
        }
    }

    fn show_rescan(&mut self, rescan: Rescan, transaction: &mut Tx) {
        let place = self.place_to_keep_while_refreshing();
        let unlisted = self.update_listed_photos(rescan.photos);
        for index in unlisted {
            self.photos.withdraw(index);
        }
        self.folder.read_at = rescan.listed_at;
        self.folder.files_not_shown = rescan.files_not_shown;
        self.reorder(transaction);
        if let Some(place) = place {
            self.keep_place_in_grid(place, transaction);
        }
        self.open_again_what_is_awaited(transaction);
        self.show_current_photo_in_inspector();
    }

    pub(super) fn place_to_keep_while_refreshing(&self) -> Option<super::grid::PlaceInGrid> {
        match self.browsing.view_mode() {
            ViewMode::Grid => self.place_to_keep_in_grid(),
            ViewMode::Single { .. } | ViewMode::Compare { .. } => None,
        }
    }

    fn update_listed_photos(&mut self, photos: Vec<RescannedPhoto>) -> Vec<usize> {
        let mut unlisted: HashMap<PathBuf, usize> = self
            .photos
            .indices_of_listed_photos_by_path()
            .into_iter()
            .map(|(path, index)| (path.to_owned(), index))
            .collect();
        let shown_when_started = std::mem::take(&mut self.refresh.marks_shown_when_started);
        let listed_when_started = std::mem::take(&mut self.refresh.paths_listed_when_started);
        for photo in photos {
            let path = photo.item.path();
            match unlisted.remove(&path) {
                Some(index) => {
                    let marks =
                        marks_after_refresh(&self.photos, index, shown_when_started.get(&path));
                    self.update_photo(index, photo, marks);
                }
                None => self.add_photo(photo),
            }
        }
        unlisted
            .into_iter()
            .filter(|(path, _)| listed_when_started.contains(path))
            .map(|(_, index)| index)
            .collect()
    }

    fn add_photo(&mut self, photo: RescannedPhoto) {
        let mut record = unculled_record(self.photos.image_count(), &photo.item);
        record.file_size = photo.size;
        let index = self.append_record(record);
        if let Some(reread) = photo.reread {
            self.show_reread(index, reread, MarksAfterReread::ReadFromFile);
        }
    }

    fn remember_what_is_shown_as_the_refresh_starts(&mut self) {
        self.refresh.marks_shown_when_started = self.photos.marks_shown_by_path();
        self.refresh.paths_listed_when_started = self.photos.paths_of_listed_photos();
    }

    pub(super) fn update_photo(
        &mut self,
        index: usize,
        photo: RescannedPhoto,
        marks: MarksAfterReread,
    ) {
        if !self.photos.update_files(index, photo.size, &photo.item) {
            return;
        }
        self.loader.replace(index, photo.item);
        match photo.reread {
            Some(reread) => {
                let typed = self.typed_into(index);
                self.forget_what_was_shown_of(index);
                self.show_reread(index, reread, marks);
                self.type_again(index, typed);
            }
            None if self.loader.is_unreadable(index) => self.retry_thumbnail(index),
            None => {}
        }
    }

    // why: pictures decoded, or being decoded, before a DNG was turned carry its old orientation
    pub(super) fn decode_again(&mut self, index: usize) {
        self.thumbnails.forget(index);
        self.loader.forget(index);
        self.loupe.images.remove(&index);
    }

    pub(super) fn retry_thumbnail(&mut self, index: usize) {
        self.thumbnails.forget(index);
        self.loader.forget_unreadable(index);
        self.loupe.images.remove(&index);
    }

    pub(super) fn forget_what_was_shown_of(&mut self, index: usize) {
        let Some(photo) = self.photos.forget_what_was_read_of(index) else {
            return;
        };
        self.thumbnails.forget(index);
        self.loader.forget(index);
        self.loupe.images.remove(&index);
        self.histograms.forget(photo);
        self.metadata.forget_what_was_read_of(photo);
    }

    fn show_reread(&mut self, index: usize, reread: Reread, marks_policy: MarksAfterReread) {
        let marks = match marks_policy {
            MarksAfterReread::KeepWhatIsShown(shown) => shown,
            MarksAfterReread::ReadFromFile => reread
                .scanned
                .as_ref()
                .map(|scanned| scanned.marks)
                .unwrap_or_default(),
        };
        let stated =
            (reread.scanned.as_ref()).map_or_else(Default::default, |scanned| scanned.crop);
        let Some(photo) = self.photos.show_reread(index, reread.facts, marks, stated) else {
            return;
        };
        if let Some(scanned) = reread.scanned {
            self.metadata.note_scanned_fields(photo, scanned.fields);
        }
    }
}

fn rescan_folders(
    folders: &[PathBuf],
    known_sizes: &HashMap<PathBuf, u64>,
    read_at: SystemTime,
    unsaved: &UnsavedChanges,
) -> Result<Rescan, AppError> {
    let listed_at = SystemTime::now();
    let listing = library::items_in_folders(folders)?;
    let photos = photorig_meta::listing_each_folder_once(|| {
        listing
            .items
            .into_iter()
            .map(|item| {
                let known_size = known_sizes.get(&item.path()).copied();
                inspect(item, known_size, read_at, unsaved)
            })
            .collect()
    });
    Ok(Rescan {
        listed_at,
        photos,
        files_not_shown: listing.files_not_shown,
    })
}

pub(super) fn inspect(
    item: Item,
    known_size: Option<u64>,
    read_at: SystemTime,
    unsaved: &UnsavedChanges,
) -> RescannedPhoto {
    let path = item.path();
    let stamp = stamp_of(&item);
    let reread = needs_rereading(known_size, &stamp, read_at).then(|| read_again(&path, unsaved));
    RescannedPhoto {
        item,
        size: stamp.size,
        reread,
    }
}

fn stamp_of(item: &Item) -> FileStamp {
    let path = item.path();
    let watched = [
        Some(path.clone()),
        item.companion(),
        Some(photorig_meta::sidecar_of(&path)),
    ];
    let size = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
    let latest_modification = watched
        .into_iter()
        .flatten()
        .filter_map(|file| std::fs::metadata(file).ok()?.modified().ok())
        .max();
    FileStamp {
        size,
        latest_modification,
    }
}

fn needs_rereading(known_size: Option<u64>, stamp: &FileStamp, read_at: SystemTime) -> bool {
    let Some(known_size) = known_size else {
        return true;
    };
    let size_changed = known_size != 0 && known_size != stamp.size;
    size_changed || was_modified_since(stamp.latest_modification, read_at)
}

fn was_modified_since(modification: Option<SystemTime>, read_at: SystemTime) -> bool {
    modification.is_some_and(|modified| modified + COARSEST_FILE_TIME >= read_at)
}

fn read_again(path: &Path, unsaved: &UnsavedChanges) -> Reread {
    Reread {
        facts: read_capture_facts(path),
        scanned: scan_sidecar(photorig_core::ImageId(0), path, unsaved),
    }
}

fn marks_after_refresh(
    photos: &Photos,
    index: usize,
    shown_before: Option<&Marks>,
) -> MarksAfterReread {
    match shown_before {
        Some(&shown_before) => {
            MarksAfterReread::keeping_edits(photos.marks_shown_of(index), shown_before)
        }
        None => MarksAfterReread::ReadFromFile,
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::{Action, Rating};

    use super::*;
    use crate::state::Placeholder;
    use crate::state::tests::five_column_state;

    fn stamp(size: u64, seconds_after_reading: Option<i64>, read_at: SystemTime) -> FileStamp {
        let modified = seconds_after_reading.map(|seconds| match seconds >= 0 {
            true => read_at + Duration::from_secs(seconds as u64),
            false => read_at - Duration::from_secs(seconds.unsigned_abs()),
        });
        FileStamp {
            size,
            latest_modification: modified,
        }
    }

    fn now() -> SystemTime {
        SystemTime::now()
    }

    #[test]
    fn a_file_never_seen_before_is_read() {
        let read_at = now();

        assert!(needs_rereading(
            None,
            &stamp(10, Some(-100), read_at),
            read_at
        ));
    }

    #[test]
    fn a_file_untouched_since_it_was_read_is_left_alone() {
        let read_at = now();

        assert!(!needs_rereading(
            Some(10),
            &stamp(10, Some(-100), read_at),
            read_at
        ));
    }

    #[test]
    fn a_file_modified_after_it_was_read_is_read_again() {
        let read_at = now();

        assert!(needs_rereading(
            Some(10),
            &stamp(10, Some(5), read_at),
            read_at
        ));
    }

    #[test]
    fn a_file_of_another_size_is_read_again_even_with_an_old_modification_time() {
        let read_at = now();

        assert!(needs_rereading(
            Some(10),
            &stamp(12, Some(-100), read_at),
            read_at
        ));
    }

    #[test]
    fn an_unknown_size_does_not_count_as_a_change() {
        let read_at = now();

        assert!(!needs_rereading(
            Some(0),
            &stamp(12, Some(-100), read_at),
            read_at
        ));
    }

    #[test]
    fn a_modification_just_before_reading_counts_for_coarse_file_systems() {
        let read_at = now();

        assert!(needs_rereading(
            Some(10),
            &stamp(10, Some(-1), read_at),
            read_at
        ));
    }

    fn rescan_of_every_photo_read_before(photo_count: u32) -> Rescan {
        Rescan {
            listed_at: SystemTime::UNIX_EPOCH,
            photos: (0..photo_count)
                .map(|number| {
                    let unsaved = UnsavedChanges::default();
                    inspect(
                        Item::Synthetic(number),
                        None,
                        SystemTime::UNIX_EPOCH,
                        &unsaved,
                    )
                })
                .collect(),
            files_not_shown: FilesNotShown::default(),
        }
    }

    #[test]
    fn a_rating_given_while_the_refresh_was_running_survives_its_result() {
        let mut state = five_column_state(3);
        state.remember_what_is_shown_as_the_refresh_starts();
        state.select(0);
        state.apply(Action::Rate3, &mut Tx::default());
        state.select(2);

        state.show_rescan(rescan_of_every_photo_read_before(3), &mut Tx::default());

        assert_eq!(state.photos.records()[0].rating, Rating::new(3).unwrap());
    }

    #[test]
    fn a_photo_that_landed_while_the_refresh_was_running_stays_listed() {
        let mut state = five_column_state(3);
        state.remember_what_is_shown_as_the_refresh_starts();
        let landed = state.append_record(unculled_record(3, &Item::Synthetic(3)));

        state.show_rescan(rescan_of_every_photo_read_before(3), &mut Tx::default());

        assert!(!state.photos.placeholders().contains(landed));
        assert_eq!(state.photos.photo_count(), 4);
    }

    #[test]
    fn the_refresh_after_a_photo_landed_during_the_previous_one_does_not_list_it_twice() {
        let mut state = five_column_state(3);
        state.remember_what_is_shown_as_the_refresh_starts();
        state.append_record(unculled_record(3, &Item::Synthetic(3)));
        state.show_rescan(rescan_of_every_photo_read_before(3), &mut Tx::default());

        state.remember_what_is_shown_as_the_refresh_starts();
        state.show_rescan(rescan_of_every_photo_read_before(4), &mut Tx::default());

        assert_eq!(state.photos.image_count(), 4);
        assert_eq!(state.photos.photo_count(), 4);
    }

    #[test]
    fn a_photo_removed_while_the_refresh_was_running_is_withdrawn() {
        let mut state = five_column_state(3);
        state.remember_what_is_shown_as_the_refresh_starts();

        state.show_rescan(rescan_of_every_photo_read_before(2), &mut Tx::default());

        assert!(state.photos.placeholders().is_withdrawn(2));
        assert_eq!(state.photos.photo_count(), 2);
    }

    #[test]
    fn a_photo_still_copying_when_the_refresh_started_keeps_copying() {
        let mut state = five_column_state(2);
        let copying = state.append_record(unculled_record(2, &Item::Synthetic(2)));
        state.photos.stage_copying(copying);
        state.remember_what_is_shown_as_the_refresh_starts();

        state.show_rescan(rescan_of_every_photo_read_before(2), &mut Tx::default());

        assert_eq!(
            state.photos.placeholders().get(copying),
            Some(Placeholder::Copying)
        );
    }
}
