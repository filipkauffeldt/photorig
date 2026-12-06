use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};

use cull_core::ImageId;
use cull_meta::Crop;
use rune::Waker;

use super::edited_photos::Marks;
use super::field::search_text_of;
use super::in_camera_rating::read_photo_metadata_showing_the_in_camera_rating;

pub(crate) struct ScannedPhoto {
    pub(crate) photo: ImageId,
    pub(crate) marks: Marks,
    pub(crate) search_text: String,
    pub(crate) crop: Option<Crop>,
}

pub(crate) struct MarkScan {
    found: Receiver<ScannedPhoto>,
    waker: Arc<OnceLock<Waker>>,
    finished: Arc<AtomicBool>,
}

impl MarkScan {
    pub(crate) fn of(photos: Vec<(ImageId, PathBuf)>) -> std::io::Result<Self> {
        let (sender, found) = mpsc::channel();
        let waker = Arc::new(OnceLock::<Waker>::new());
        let wake = waker.clone();
        let finished = Arc::new(AtomicBool::new(false));
        let announce_finish = finished.clone();
        std::thread::Builder::new()
            .name("mark-scan".into())
            .spawn(move || {
                send_each_scanned_photo(photos, &sender, &wake);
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
        self.found.try_iter().collect()
    }
}

fn send_each_scanned_photo(
    photos: Vec<(ImageId, PathBuf)>,
    sender: &mpsc::Sender<ScannedPhoto>,
    waker: &OnceLock<Waker>,
) {
    for (photo, path) in photos {
        let Some(scanned) = scan_sidecar(photo, &path) else {
            continue;
        };
        if sender.send(scanned).is_err() {
            return;
        }
        if let Some(wake) = waker.get() {
            wake();
        }
    }
}

pub(crate) fn scan_sidecar(photo: ImageId, path: &Path) -> Option<ScannedPhoto> {
    let metadata = read_photo_metadata_showing_the_in_camera_rating(path).ok()?;
    let marks = Marks {
        rating: metadata.rating,
        label: metadata.label,
        tagged: metadata.tagged,
        orientation: metadata.orientation,
    };
    let search_text = search_text_of(&metadata.fields);
    let has_search_text = !search_text.trim().is_empty();
    let crop = metadata.crop;
    (marks != Marks::default() || has_search_text || crop.is_some()).then(|| ScannedPhoto {
        photo,
        marks,
        search_text: search_text.trim().to_owned(),
        crop,
    })
}
