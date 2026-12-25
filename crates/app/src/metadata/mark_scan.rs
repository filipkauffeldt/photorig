use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use photorig_core::{ImageId, MetadataFields};
use photorig_meta::CropStatement;
use rune::Waker;

use super::edited_photos::Marks;
use super::field::search_text_of;
use super::in_camera_rating::read_photo_metadata_showing_the_in_camera_rating;
use super::store::SaveFence;
use super::unsaved::UnsavedChanges;
use crate::contained_panic::contain_a_panic;
use crate::work_gate::WorkGate;

const PHOTOS_PER_BATCH: usize = 128;
const MOST_TIME_PER_BATCH: Duration = Duration::from_millis(50);

pub(crate) struct ScannedPhoto {
    pub(crate) photo: ImageId,
    pub(crate) marks: Marks,
    pub(crate) fields: MetadataFields,
    pub(crate) crop: CropStatement,
}

#[derive(Default)]
pub(crate) struct ScanBatch {
    pub(crate) read: Vec<ImageId>,
    pub(crate) found: Vec<ScannedPhoto>,
}

#[derive(Clone, Default)]
struct ScanSignals {
    waker: Arc<OnceLock<Waker>>,
    finished: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl ScanSignals {
    fn wake(&self) {
        if let Some(wake) = self.waker.get() {
            wake();
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

pub(crate) struct MarkScan {
    batches: Receiver<ScanBatch>,
    signals: ScanSignals,
}

impl Drop for MarkScan {
    fn drop(&mut self) {
        self.signals.cancelled.store(true, Ordering::Release);
    }
}

impl MarkScan {
    pub(crate) fn of(
        photos: Vec<(ImageId, PathBuf)>,
        saves_flushed: SaveFence,
        unsaved: UnsavedChanges,
        gate: WorkGate,
    ) -> std::io::Result<Self> {
        let scan = move |photo, path: &Path| {
            gate.wait_while_held();
            scan_sidecar(photo, path, &unsaved)
        };
        Self::scanning_with(photos, scan, MOST_TIME_PER_BATCH, saves_flushed)
    }

    fn scanning_with(
        photos: Vec<(ImageId, PathBuf)>,
        scan: impl Fn(ImageId, &Path) -> Option<ScannedPhoto> + Send + 'static,
        most_time_per_batch: Duration,
        saves_flushed: SaveFence,
    ) -> std::io::Result<Self> {
        let (sender, batches) = mpsc::channel();
        let signals = ScanSignals::default();
        let scan_signals = signals.clone();
        std::thread::Builder::new()
            .name("mark-scan".into())
            .spawn(move || {
                saves_flushed.wait();
                photorig_meta::listing_each_folder_once(|| {
                    send_scanned_photos_in_batches(
                        photos,
                        &scan,
                        &sender,
                        &scan_signals,
                        most_time_per_batch,
                    );
                });
                scan_signals.finished.store(true, Ordering::Release);
                scan_signals.wake();
            })?;
        Ok(Self { batches, signals })
    }

    pub(crate) fn has_found_everything(&self) -> bool {
        self.signals.finished.load(Ordering::Acquire)
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        let missed_the_end = self.has_found_everything();
        self.signals.waker.set(waker.clone()).ok();
        if missed_the_end {
            waker();
        }
    }

    pub(crate) fn take_scanned(&self) -> ScanBatch {
        let mut all = ScanBatch::default();
        for batch in self.batches.try_iter() {
            all.read.extend(batch.read);
            all.found.extend(batch.found);
        }
        all
    }
}

fn send_scanned_photos_in_batches(
    photos: Vec<(ImageId, PathBuf)>,
    scan: &impl Fn(ImageId, &Path) -> Option<ScannedPhoto>,
    sender: &mpsc::Sender<ScanBatch>,
    signals: &ScanSignals,
    most_time_per_batch: Duration,
) {
    let mut batch = ScanBatch::default();
    let mut last_delivery = Instant::now();
    for (photo, path) in photos {
        if signals.is_cancelled() {
            return;
        }
        // A photo whose scan panics counts as read and unmarked, like one that cannot be read.
        batch
            .found
            .extend(contain_a_panic(|| scan(photo, &path)).ok().flatten());
        batch.read.push(photo);
        let is_due =
            batch.found.len() >= PHOTOS_PER_BATCH || last_delivery.elapsed() >= most_time_per_batch;
        if is_due {
            if !deliver_and_wake(&mut batch, sender, signals) {
                return;
            }
            last_delivery = Instant::now();
        }
    }
    deliver_and_wake(&mut batch, sender, signals);
}

fn deliver_and_wake(
    batch: &mut ScanBatch,
    sender: &mpsc::Sender<ScanBatch>,
    signals: &ScanSignals,
) -> bool {
    if batch.read.is_empty() {
        return true;
    }
    if sender.send(std::mem::take(batch)).is_err() {
        return false;
    }
    signals.wake();
    true
}

pub(crate) fn scan_sidecar(
    photo: ImageId,
    path: &Path,
    unsaved: &UnsavedChanges,
) -> Option<ScannedPhoto> {
    let metadata = unsaved
        .applied_to(path, read_photo_metadata_showing_the_in_camera_rating)
        .ok()?;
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

    use photorig_core::Rating;
    use photorig_meta::{MetadataChange, PhotoMetadata, write_photo_metadata};

    use super::*;
    use crate::facts::tests::jpeg_taken_with;
    use crate::metadata::store::{MetadataStore, SidecarStore};

    const PHOTO_COUNT: usize = 300;
    const NEVER: Duration = Duration::from_secs(3600);

    fn unchanged_scan(photo: ImageId, path: &Path) -> Option<ScannedPhoto> {
        scan_sidecar(photo, path, &UnsavedChanges::default())
    }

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

    fn unscanned_paths(count: usize) -> Vec<(ImageId, PathBuf)> {
        (0..count)
            .map(|index| (ImageId(index as u64), PathBuf::from(format!("{index}.jpg"))))
            .collect()
    }

    fn found_nothing_marked(photo: ImageId) -> ScannedPhoto {
        ScannedPhoto {
            photo,
            marks: Marks::default(),
            fields: MetadataFields::default(),
            crop: Default::default(),
        }
    }

    fn signals_counting_wakes() -> (Arc<AtomicUsize>, ScanSignals) {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = wakes.clone();
        let waker: Waker = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        let signals = ScanSignals::default();
        signals.waker.set(waker).ok();
        (wakes, signals)
    }

    #[test]
    fn scans_only_after_the_saves_flushed_before_it_are_written() {
        let folder = tempfile::tempdir().unwrap();
        let photo = folder.path().join("a.NEF");
        std::fs::write(&photo, b"raw bytes").unwrap();
        let slow_disk = WorkGate::default();
        slow_disk.hold();
        let mut store = SidecarStore::with_write_gate(slow_disk.clone());
        store.save(&photo, MetadataChange::of_rating(Rating::new(3).unwrap()));
        let sidecar = folder.path().join("a.xmp");
        let (scanned, sidecars_seen) = mpsc::channel();
        let _scan = MarkScan::scanning_with(
            vec![(ImageId(0), photo)],
            move |_, _| {
                scanned.send(sidecar.exists()).ok();
                None
            },
            NEVER,
            store.fence_saves(),
        )
        .unwrap();

        assert!(
            sidecars_seen
                .recv_timeout(Duration::from_millis(100))
                .is_err()
        );
        slow_disk.release();

        assert!(sidecars_seen.recv_timeout(Duration::from_secs(30)).unwrap());
    }

    #[test]
    fn delivers_every_photo_of_a_jpeg_folder_with_far_fewer_wakes_than_photos() {
        let (_folder, photos) = folder_of_rated_jpegs(PHOTO_COUNT);
        let (sender, found) = mpsc::channel();
        let (wakes, signals) = signals_counting_wakes();

        send_scanned_photos_in_batches(photos, &unchanged_scan, &sender, &signals, NEVER);

        let delivered: Vec<ScannedPhoto> = found.try_iter().flat_map(|batch| batch.found).collect();
        assert_eq!(delivered.len(), PHOTO_COUNT);
        assert!(
            delivered
                .iter()
                .all(|scanned| scanned.marks.rating == Rating::new(3).unwrap())
        );
        assert_eq!(
            wakes.load(Ordering::Relaxed),
            PHOTO_COUNT.div_ceil(PHOTOS_PER_BATCH)
        );
    }

    #[test]
    fn delivers_a_batch_that_is_older_than_the_time_limit_without_waiting_for_more_photos() {
        let (_folder, photos) = folder_of_rated_jpegs(5);
        let (sender, found) = mpsc::channel();
        let (wakes, signals) = signals_counting_wakes();

        send_scanned_photos_in_batches(photos, &unchanged_scan, &sender, &signals, Duration::ZERO);

        assert_eq!(found.try_iter().flat_map(|batch| batch.found).count(), 5);
        assert_eq!(wakes.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn a_running_scan_hands_every_photo_over_in_order_and_then_finishes() {
        let (_folder, photos) = folder_of_rated_jpegs(PHOTO_COUNT);
        let expected: Vec<ImageId> = photos.iter().map(|(photo, _)| *photo).collect();
        let scan =
            MarkScan::scanning_with(photos, unchanged_scan, NEVER, SaveFence::already_passed())
                .unwrap();
        let give_up = Instant::now() + Duration::from_secs(30);
        while !scan.has_found_everything() && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(scan.has_found_everything());
        let delivered: Vec<ImageId> = scan
            .take_scanned()
            .found
            .into_iter()
            .map(|scanned| scanned.photo)
            .collect();
        assert_eq!(delivered, expected);
    }

    #[test]
    fn a_scan_that_panics_on_one_photo_goes_on_and_finishes() {
        let scan = MarkScan::scanning_with(
            unscanned_paths(3),
            |photo, _| {
                assert_ne!(photo, ImageId(1), "scanning fails");
                Some(found_nothing_marked(photo))
            },
            NEVER,
            SaveFence::already_passed(),
        )
        .unwrap();

        let give_up = Instant::now() + Duration::from_secs(30);
        while !scan.has_found_everything() && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(scan.has_found_everything());
        let scanned = scan.take_scanned();
        assert_eq!(scanned.read, [ImageId(0), ImageId(1), ImageId(2)]);
        let found: Vec<ImageId> = scanned.found.iter().map(|scanned| scanned.photo).collect();
        assert_eq!(found, [ImageId(0), ImageId(2)]);
    }

    #[test]
    fn a_cancelled_scan_reads_no_further_photos_even_when_none_of_them_have_marks() {
        let scanned_photos = AtomicUsize::new(0);
        let (sender, _found) = mpsc::channel();
        let signals = ScanSignals::default();
        let scan = |_: ImageId, _: &Path| {
            let scanned_so_far = scanned_photos.fetch_add(1, Ordering::Relaxed) + 1;
            if scanned_so_far == 3 {
                signals.cancelled.store(true, Ordering::Release);
            }
            None
        };

        send_scanned_photos_in_batches(unscanned_paths(1000), &scan, &sender, &signals, NEVER);

        assert_eq!(scanned_photos.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn dropping_a_scan_cancels_it() {
        let scan =
            MarkScan::scanning_with(Vec::new(), |_, _| None, NEVER, SaveFence::already_passed())
                .unwrap();
        let signals = scan.signals.clone();

        drop(scan);

        assert!(signals.is_cancelled());
    }

    #[test]
    fn a_scan_whose_receiver_is_gone_stops_at_its_next_delivery() {
        let scanned_photos = AtomicUsize::new(0);
        let (sender, found) = mpsc::channel();
        drop(found);
        let scan = |photo: ImageId, _: &Path| {
            scanned_photos.fetch_add(1, Ordering::Relaxed);
            Some(found_nothing_marked(photo))
        };

        send_scanned_photos_in_batches(
            unscanned_paths(1000),
            &scan,
            &sender,
            &ScanSignals::default(),
            Duration::ZERO,
        );

        assert_eq!(scanned_photos.load(Ordering::Relaxed), 1);
    }
}
