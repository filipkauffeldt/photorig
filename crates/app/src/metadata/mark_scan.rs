use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use photorig_core::{ImageId, MetadataFields};
use photorig_meta::Crop;
use rune::Waker;

use super::edited_photos::Marks;
use super::field::search_text_of;
use super::in_camera_rating::read_photo_metadata_showing_the_in_camera_rating;

const PHOTOS_PER_BATCH: usize = 128;
const MOST_TIME_PER_BATCH: Duration = Duration::from_millis(50);

pub(crate) struct ScannedPhoto {
    pub(crate) photo: ImageId,
    pub(crate) marks: Marks,
    pub(crate) fields: MetadataFields,
    pub(crate) crop: Option<Crop>,
}

pub(crate) struct MarkScan {
    found: Receiver<Vec<ScannedPhoto>>,
    waker: Arc<OnceLock<Waker>>,
    finished: Arc<AtomicBool>,
}

impl MarkScan {
    pub(crate) fn of(photos: Vec<(ImageId, PathBuf)>) -> std::io::Result<Self> {
        Self::scanning(photos, MOST_TIME_PER_BATCH)
    }

    fn scanning(
        photos: Vec<(ImageId, PathBuf)>,
        most_time_per_batch: Duration,
    ) -> std::io::Result<Self> {
        let (sender, found) = mpsc::channel();
        let waker = Arc::new(OnceLock::<Waker>::new());
        let wake = waker.clone();
        let finished = Arc::new(AtomicBool::new(false));
        let announce_finish = finished.clone();
        std::thread::Builder::new()
            .name("mark-scan".into())
            .spawn(move || {
                send_scanned_photos_in_batches(photos, &sender, &wake, most_time_per_batch);
                announce_finish.store(true, Ordering::Release);
                if let Some(wake) = wake.get() {
                    wake();
                }
            })?;
        Ok(Self {
            found,
            waker,
            finished,
        })
    }

    pub(crate) fn has_found_everything(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        let missed_the_end = self.has_found_everything();
        self.waker.set(waker.clone()).ok();
        if missed_the_end {
            waker();
        }
    }

    pub(crate) fn take_found(&self) -> Vec<ScannedPhoto> {
        self.found.try_iter().flatten().collect()
    }
}

fn send_scanned_photos_in_batches(
    photos: Vec<(ImageId, PathBuf)>,
    sender: &mpsc::Sender<Vec<ScannedPhoto>>,
    waker: &OnceLock<Waker>,
    most_time_per_batch: Duration,
) {
    let mut batch = Vec::with_capacity(PHOTOS_PER_BATCH);
    let mut last_delivery = Instant::now();
    for (photo, path) in photos {
        batch.extend(scan_sidecar(photo, &path));
        let is_due =
            batch.len() >= PHOTOS_PER_BATCH || last_delivery.elapsed() >= most_time_per_batch;
        if is_due {
            if !deliver_and_wake(&mut batch, sender, waker) {
                return;
            }
            last_delivery = Instant::now();
        }
    }
    deliver_and_wake(&mut batch, sender, waker);
}

fn deliver_and_wake(
    batch: &mut Vec<ScannedPhoto>,
    sender: &mpsc::Sender<Vec<ScannedPhoto>>,
    waker: &OnceLock<Waker>,
) -> bool {
    if batch.is_empty() {
        return true;
    }
    if sender.send(std::mem::take(batch)).is_err() {
        return false;
    }
    if let Some(wake) = waker.get() {
        wake();
    }
    true
}

pub(crate) fn scan_sidecar(photo: ImageId, path: &Path) -> Option<ScannedPhoto> {
    let metadata = read_photo_metadata_showing_the_in_camera_rating(path).ok()?;
    let marks = Marks {
        rating: metadata.rating,
        label: metadata.label,
        tagged: metadata.tagged,
        orientation: metadata.orientation,
    };
    let has_search_text = !search_text_of(&metadata.fields).trim().is_empty();
    let crop = metadata.crop;
    (marks != Marks::default() || has_search_text || crop.is_some()).then_some(ScannedPhoto {
        photo,
        marks,
        fields: metadata.fields,
        crop,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use photorig_core::Rating;
    use photorig_meta::{PhotoMetadata, write_photo_metadata};

    use super::*;
    use crate::facts::tests::jpeg_taken_with;

    const PHOTO_COUNT: usize = 300;
    const NEVER: Duration = Duration::from_secs(3600);

    fn folder_of_rated_jpegs(count: usize) -> (tempfile::TempDir, Vec<(ImageId, PathBuf)>) {
        let folder = tempfile::tempdir().unwrap();
        let rated = PhotoMetadata {
            rating: Rating(3),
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

    fn counting_waker() -> (Arc<AtomicUsize>, OnceLock<Waker>) {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = wakes.clone();
        let waker: Waker = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        let cell = OnceLock::new();
        cell.set(waker).ok();
        (wakes, cell)
    }

    #[test]
    fn delivers_every_photo_of_a_jpeg_folder_with_far_fewer_wakes_than_photos() {
        let (_folder, photos) = folder_of_rated_jpegs(PHOTO_COUNT);
        let (sender, found) = mpsc::channel();
        let (wakes, waker) = counting_waker();

        send_scanned_photos_in_batches(photos, &sender, &waker, NEVER);

        let delivered: Vec<ScannedPhoto> = found.try_iter().flatten().collect();
        assert_eq!(delivered.len(), PHOTO_COUNT);
        assert!(
            delivered
                .iter()
                .all(|scanned| scanned.marks.rating == Rating(3))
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
        let (wakes, waker) = counting_waker();

        send_scanned_photos_in_batches(photos, &sender, &waker, Duration::ZERO);

        assert_eq!(found.try_iter().flatten().count(), 5);
        assert_eq!(wakes.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn a_running_scan_hands_every_photo_over_in_order_and_then_finishes() {
        let (_folder, photos) = folder_of_rated_jpegs(PHOTO_COUNT);
        let expected: Vec<ImageId> = photos.iter().map(|(photo, _)| *photo).collect();
        let scan = MarkScan::scanning(photos, NEVER).unwrap();
        let mut delivered = Vec::new();
        let give_up = Instant::now() + Duration::from_secs(30);
        while !scan.has_found_everything() && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(5));
        }

        delivered.extend(scan.take_found().into_iter().map(|scanned| scanned.photo));

        assert_eq!(delivered, expected);
    }
}
