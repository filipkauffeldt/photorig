use std::path::{Path, PathBuf};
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
}

impl MarkScan {
    pub(crate) fn of(photos: Vec<(ImageId, PathBuf)>) -> std::io::Result<Self> {
        let (sender, found) = mpsc::channel();
        let waker = Arc::new(OnceLock::<Waker>::new());
        let wake = waker.clone();
        std::thread::Builder::new()
            .name("mark-scan".into())
            .spawn(move || {
                for (photo, path) in photos {
                    let Some(scanned) = scan_sidecar(photo, &path) else {
                        continue;
                    };
                    if sender.send(scanned).is_err() {
                        return;
                    }
                    if let Some(wake) = wake.get() {
                        wake();
                    }
                }
            })?;
        Ok(Self { found, waker })
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        self.waker.set(waker).ok();
    }

    pub(crate) fn take_found(&self) -> Vec<ScannedPhoto> {
        self.found.try_iter().collect()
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
