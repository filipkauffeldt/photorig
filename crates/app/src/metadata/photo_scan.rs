use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use photorig_core::{ImageId, MetadataFields};
use photorig_meta::{CropStatement, PhotoMetadata};
use rune::Waker;

use super::edited_photos::Marks;
use super::field::search_text_of;
use super::in_camera_rating::{
    read_photo_metadata_showing, read_photo_metadata_showing_the_in_camera_rating,
};
use super::store::SaveFence;
use super::unsaved::UnsavedChanges;
use crate::contained_panic::contain_a_panic;
use crate::facts::{CaptureFacts, read_capture_facts_and_rating};
use crate::work_gate::WorkGate;

// why: a hard drive serves one read at a time, and more threads than this gain an SSD little
const READERS: usize = 4;
// why: every batch puts the whole folder in order again
const TIME_BETWEEN_BATCHES: Duration = Duration::from_millis(200);

pub(crate) struct ScannedPhoto {
    pub(crate) photo: ImageId,
    pub(crate) marks: Marks,
    pub(crate) fields: MetadataFields,
    pub(crate) crop: CropStatement,
}

pub(crate) struct ReadPhoto {
    pub(crate) photo: ImageId,
    pub(crate) file_size: u64,
    pub(crate) facts: Option<CaptureFacts>,
    pub(crate) found: Option<ScannedPhoto>,
}

impl ReadPhoto {
    fn unreadable(photo: ImageId) -> Self {
        Self {
            photo,
            file_size: 0,
            facts: None,
            found: None,
        }
    }
}

struct ReadSoFar {
    photos: Vec<ReadPhoto>,
    last_taken: Instant,
    has_woken: bool,
    finished: bool,
    waker: Option<Waker>,
}

impl ReadSoFar {
    fn waker_if_due(&mut self, time_between_batches: Duration) -> Option<Waker> {
        let batch_is_due = !self.photos.is_empty()
            && !self.has_woken
            && self.last_taken.elapsed() >= time_between_batches;
        let waker = (self.finished || batch_is_due)
            .then(|| self.waker.clone())
            .flatten()?;
        self.has_woken = true;
        Some(waker)
    }
}

struct Shared {
    unread: Mutex<std::vec::IntoIter<(ImageId, PathBuf)>>,
    gate: WorkGate,
    read: Mutex<ReadSoFar>,
    time_between_batches: Duration,
    cancelled: AtomicBool,
}

impl Shared {
    fn next_unread(&self) -> Option<(ImageId, PathBuf)> {
        let mut unread = lock(&self.unread);
        let next = unread.next()?;
        self.gate.wait_while_held();
        (!self.is_cancelled()).then_some(next)
    }

    fn add(&self, photo: ReadPhoto) {
        self.change_and_wake_if_due(|read| read.photos.push(photo));
    }

    fn finish(&self) {
        self.change_and_wake_if_due(|read| read.finished = true);
    }

    fn change_and_wake_if_due(&self, change: impl FnOnce(&mut ReadSoFar)) {
        let mut read = lock(&self.read);
        change(&mut read);
        let waker = read.waker_if_due(self.time_between_batches);
        drop(read);
        if let Some(wake) = waker {
            wake();
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

fn lock<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct PhotoScan {
    shared: Arc<Shared>,
    coordinator: Option<JoinHandle<()>>,
}

impl Drop for PhotoScan {
    fn drop(&mut self) {
        self.shared.cancelled.store(true, Ordering::Release);
    }
}

impl PhotoScan {
    pub(crate) fn of(
        photos: Vec<(ImageId, PathBuf)>,
        saves_flushed: SaveFence,
        unsaved: UnsavedChanges,
        gate: WorkGate,
    ) -> Self {
        let read = move |photo, path: &Path| read_photo(photo, path, &unsaved);
        Self::reading_with(photos, read, TIME_BETWEEN_BATCHES, saves_flushed, gate)
    }

    fn reading_with(
        photos: Vec<(ImageId, PathBuf)>,
        read: impl Fn(ImageId, &Path) -> ReadPhoto + Send + Sync + 'static,
        time_between_batches: Duration,
        saves_flushed: SaveFence,
        gate: WorkGate,
    ) -> Self {
        let shared = Arc::new(Shared {
            unread: Mutex::new(photos.into_iter()),
            gate,
            read: Mutex::new(ReadSoFar {
                photos: Vec::new(),
                last_taken: Instant::now(),
                has_woken: false,
                finished: false,
                waker: None,
            }),
            time_between_batches,
            cancelled: AtomicBool::new(false),
        });
        let scanned = shared.clone();
        let scan = Arc::new(move || {
            saves_flushed.wait();
            read_every_photo(&scanned, &read);
            scanned.finish();
        });
        let background_scan = scan.clone();
        let coordinator = std::thread::Builder::new()
            .name("photo-scan".into())
            .spawn(move || background_scan())
            .inspect_err(|error| {
                eprintln!("photo scan: {error}; reading on the UI thread");
                scan();
            })
            .ok();
        Self {
            shared,
            coordinator,
        }
    }

    pub(crate) fn has_read_everything(&self) -> bool {
        lock(&self.shared.read).finished
    }

    pub(crate) fn wait_until_finished(&mut self) {
        if let Some(coordinator) = self.coordinator.take() {
            coordinator.join().ok();
        }
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        (self.shared).change_and_wake_if_due(|read| read.waker = Some(waker));
    }

    pub(crate) fn take_read(&self) -> Vec<ReadPhoto> {
        let mut read = lock(&self.shared.read);
        let is_due = read.last_taken.elapsed() >= self.shared.time_between_batches;
        if read.photos.is_empty() || !(read.finished || is_due) {
            return Vec::new();
        }
        read.last_taken = Instant::now();
        read.has_woken = false;
        std::mem::take(&mut read.photos)
    }
}

fn read_every_photo(shared: &Shared, read: &(impl Fn(ImageId, &Path) -> ReadPhoto + Sync)) {
    let read_until_none_is_left = || {
        photorig_meta::listing_each_folder_once(|| {
            while let Some((photo, path)) = shared.next_unread() {
                let read = contain_a_panic(|| read(photo, &path));
                shared.add(read.unwrap_or_else(|_| ReadPhoto::unreadable(photo)));
            }
        });
    };
    std::thread::scope(|scope| {
        for number in 1..READERS {
            let started = std::thread::Builder::new()
                .name(format!("photo-scan-{number}"))
                .spawn_scoped(scope, read_until_none_is_left);
            if let Err(error) = started {
                eprintln!("photo scan: {error}; reading with fewer threads");
            }
        }
        read_until_none_is_left();
    });
}

fn read_photo(photo: ImageId, path: &Path, unsaved: &UnsavedChanges) -> ReadPhoto {
    let read = read_capture_facts_and_rating(path);
    let read_metadata = |path: &Path| read_photo_metadata_showing(path, |_| read.in_camera_rating);
    ReadPhoto {
        photo,
        file_size: std::fs::metadata(path).map_or(0, |metadata| metadata.len()),
        facts: Some(read.facts),
        found: contain_a_panic(|| scan_metadata(photo, path, unsaved, read_metadata))
            .ok()
            .flatten(),
    }
}

pub(crate) fn scan_sidecar(
    photo: ImageId,
    path: &Path,
    unsaved: &UnsavedChanges,
) -> Option<ScannedPhoto> {
    let read = read_photo_metadata_showing_the_in_camera_rating;
    scan_metadata(photo, path, unsaved, read)
}

fn scan_metadata(
    photo: ImageId,
    path: &Path,
    unsaved: &UnsavedChanges,
    read: impl FnOnce(&Path) -> photorig_meta::Result<PhotoMetadata>,
) -> Option<ScannedPhoto> {
    let metadata = unsaved.applied_to(path, read).ok()?;
    let marks = Marks::of(&metadata);
    let has_search_text = !search_text_of(&metadata.fields).trim().is_empty();
    let crop = metadata.crop;
    (marks != Marks::default() || has_search_text || crop != CropStatement::Unstated).then_some(
        ScannedPhoto {
            photo,
            marks,
            fields: metadata.fields,
            crop,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    use photorig_core::Rating;
    use photorig_meta::{MetadataChange, write_photo_metadata};

    use super::*;
    use crate::facts::tests::jpeg_taken_with;
    use crate::metadata::store::{MetadataStore, SidecarStore};

    const PHOTO_COUNT: usize = 300;
    const NEVER: Duration = Duration::from_secs(3600);

    fn folder_of_rated_jpegs(count: usize) -> (tempfile::TempDir, Vec<(ImageId, PathBuf)>) {
        let folder = tempfile::tempdir().unwrap();
        let rated = PhotoMetadata {
            rating: Rating::new(3).unwrap(),
            ..PhotoMetadata::default()
        };
        let jpeg = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1);
        let photos = (0..count)
            .map(|index| {
                let path = folder.path().join(format!("{index:04}.jpg"));
                std::fs::write(&path, &jpeg).unwrap();
                write_photo_metadata(&path, &rated).unwrap();
                (ImageId(index as u64), path)
            })
            .collect();
        (folder, photos)
    }

    fn unread_paths(count: usize) -> Vec<(ImageId, PathBuf)> {
        (0..count)
            .map(|index| (ImageId(index as u64), PathBuf::from(format!("{index}.jpg"))))
            .collect()
    }

    fn nothing_read_of(photo: ImageId) -> ReadPhoto {
        ReadPhoto {
            facts: Some(CaptureFacts::default()),
            ..ReadPhoto::unreadable(photo)
        }
    }

    fn scan_with(
        photos: Vec<(ImageId, PathBuf)>,
        read: impl Fn(ImageId, &Path) -> ReadPhoto + Send + Sync + 'static,
        time_between_batches: Duration,
        gate: &WorkGate,
    ) -> PhotoScan {
        PhotoScan::reading_with(
            photos,
            read,
            time_between_batches,
            SaveFence::already_passed(),
            gate.clone(),
        )
    }

    fn counting_waker() -> (Arc<AtomicUsize>, Waker) {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = wakes.clone();
        let waker: Waker = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        (wakes, waker)
    }

    #[test]
    fn reads_only_after_the_saves_flushed_before_it_are_written() {
        let folder = tempfile::tempdir().unwrap();
        let photo = folder.path().join("a.NEF");
        std::fs::write(&photo, b"raw bytes").unwrap();
        let slow_disk = WorkGate::default();
        slow_disk.hold();
        let mut store = SidecarStore::with_write_gate(slow_disk.clone());
        store.save(&photo, MetadataChange::of_rating(Rating::new(3).unwrap()));
        let sidecar = folder.path().join("a.xmp");
        let (read, sidecars_seen) = mpsc::channel();
        let _scan = PhotoScan::reading_with(
            vec![(ImageId(0), photo)],
            move |photo, _| {
                read.send(sidecar.exists()).ok();
                nothing_read_of(photo)
            },
            NEVER,
            store.fence_saves(),
            WorkGate::default(),
        );

        assert!(
            sidecars_seen
                .recv_timeout(Duration::from_millis(100))
                .is_err()
        );
        slow_disk.release();

        assert!(sidecars_seen.recv_timeout(Duration::from_secs(30)).unwrap());
    }

    #[test]
    fn hands_over_the_facts_and_marks_of_every_photo_once_with_a_single_wake() {
        let (_folder, photos) = folder_of_rated_jpegs(PHOTO_COUNT);
        let expected: Vec<ImageId> = photos.iter().map(|(photo, _)| *photo).collect();
        let (wakes, waker) = counting_waker();
        let gate = WorkGate::default();
        gate.hold();
        let read = |photo, path: &Path| read_photo(photo, path, &UnsavedChanges::default());
        let mut scan = scan_with(photos, read, NEVER, &gate);
        scan.wake_through(waker);
        gate.release();

        scan.wait_until_finished();

        let mut read = scan.take_read();
        read.sort_by_key(|read| read.photo.0);
        assert!(read.iter().map(|read| read.photo).eq(expected));
        assert!(read.iter().all(|read| {
            let taken = read.facts.as_ref().and_then(|facts| facts.capture_time);
            let rating = read.found.as_ref().map(|found| found.marks.rating);
            taken.is_some() && rating == Rating::new(3) && read.file_size > 0
        }));
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn hands_over_what_was_read_while_the_rest_is_still_unread() {
        let gate = WorkGate::default();
        gate.hold_after(2);
        let scan = scan_with(
            unread_paths(5),
            |photo, _| nothing_read_of(photo),
            Duration::ZERO,
            &gate,
        );
        let give_up = Instant::now() + Duration::from_secs(30);
        let mut read = Vec::new();

        while read.len() < 2 && Instant::now() < give_up {
            read.extend(scan.take_read());
        }

        assert_eq!(read.len(), 2);
        assert!(!scan.has_read_everything());
        gate.release();
    }

    #[test]
    fn hands_over_nothing_before_the_next_batch_is_due() {
        let gate = WorkGate::default();
        gate.hold_after(2);
        let (read_photos, were_read) = mpsc::channel();
        let scan = scan_with(
            unread_paths(5),
            move |photo, _| {
                read_photos.send(()).ok();
                nothing_read_of(photo)
            },
            NEVER,
            &gate,
        );
        for _ in 0..2 {
            were_read.recv_timeout(Duration::from_secs(30)).unwrap();
        }

        assert!(scan.take_read().is_empty());
        gate.release();
    }

    #[test]
    fn a_waker_that_comes_late_is_woken_for_what_was_read_before_it() {
        let gate = WorkGate::default();
        gate.hold_after(2);
        let mut scan = scan_with(
            unread_paths(5),
            |photo, _| nothing_read_of(photo),
            Duration::ZERO,
            &gate,
        );
        let give_up = Instant::now() + Duration::from_secs(30);
        while lock(&scan.shared.read).photos.len() < 2 && Instant::now() < give_up {
            std::thread::yield_now();
        }
        let (wakes, waker) = counting_waker();

        scan.wake_through(waker);

        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        gate.release();
        scan.wait_until_finished();
        let (wakes_after_the_end, waker) = counting_waker();
        scan.wake_through(waker);
        assert_eq!(wakes_after_the_end.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_batch_wakes_once_until_it_is_taken() {
        let (wakes, waker) = counting_waker();
        let gate = WorkGate::default();
        gate.hold();
        let mut scan = scan_with(
            unread_paths(PHOTO_COUNT),
            |photo, _| nothing_read_of(photo),
            Duration::ZERO,
            &gate,
        );
        scan.wake_through(waker);
        gate.release();

        scan.wait_until_finished();

        let of_the_batch_and_the_end = 2;
        assert_eq!(wakes.load(Ordering::Relaxed), of_the_batch_and_the_end);
    }

    #[test]
    fn a_panic_on_one_photo_leaves_it_unreadable_and_the_rest_are_read() {
        let mut scan = scan_with(
            unread_paths(9),
            |photo, _| {
                assert_ne!(photo, ImageId(1), "reading fails");
                nothing_read_of(photo)
            },
            NEVER,
            &WorkGate::default(),
        );

        scan.wait_until_finished();

        assert!(scan.has_read_everything());
        let read = scan.take_read();
        let unreadable: Vec<ImageId> = (read.iter())
            .filter(|read| read.facts.is_none())
            .map(|read| read.photo)
            .collect();
        assert_eq!(read.len(), 9);
        assert_eq!(unreadable, [ImageId(1)]);
    }

    #[test]
    fn a_dropped_scan_reads_no_further_photos() {
        let gate = WorkGate::default();
        gate.hold();
        let (read_photos, were_read) = mpsc::channel();
        let scan = scan_with(
            unread_paths(1000),
            move |photo, _| {
                read_photos.send(photo).ok();
                nothing_read_of(photo)
            },
            NEVER,
            &gate,
        );

        drop(scan);
        gate.release();

        assert!(were_read.recv_timeout(Duration::from_secs(30)).is_err());
    }
}
