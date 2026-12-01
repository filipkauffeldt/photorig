use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};

use cull_core::ImageId;
use cull_meta::read_photo_metadata;
use rune::Waker;

use super::edited_photos::Marks;

pub(crate) struct MarkScan {
    found: Receiver<(ImageId, Marks)>,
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
                    let Some(marks) = marks_on_disk(&path) else {
                        continue;
                    };
                    if sender.send((photo, marks)).is_err() {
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

    pub(crate) fn take_found(&self) -> Vec<(ImageId, Marks)> {
        self.found.try_iter().collect()
    }
}

fn marks_on_disk(path: &Path) -> Option<Marks> {
    let metadata = read_photo_metadata(path).ok()?;
    let marks = Marks {
        rating: metadata.rating,
        label: metadata.label,
        tagged: metadata.tagged,
        orientation: metadata.orientation,
    };
    (marks != Marks::default()).then_some(marks)
}
