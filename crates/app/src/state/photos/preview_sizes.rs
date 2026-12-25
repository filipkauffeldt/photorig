use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use photorig_core::ImageId;
use rune::Waker;

use super::Photos;
use crate::inbox::Inbox;
use crate::shooting_info::read_preview_only_size;
use crate::work_gate::WorkGate;

type PreviewOnlySize = Option<(u32, u32)>;
type ReadSize = (u64, ImageId, PreviewOnlySize);

// For each RAW asked about: the size of its preview where that is all there is to make a
// picture from and it is much smaller than what the camera recorded.
#[derive(Default)]
pub(super) struct PreviewSizes {
    read: HashMap<ImageId, PreviewOnlySize>,
    reading: Option<Reading>,
    listing: u64,
    arrivals: Inbox<ReadSize>,
    gate: WorkGate,
    #[cfg(test)]
    files_read: Arc<std::sync::atomic::AtomicUsize>,
}

struct Reading {
    asked: HashSet<ImageId>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl PreviewSizes {
    pub(super) fn forget_all(&mut self) {
        self.read.clear();
        self.reading = None;
        self.listing += 1;
    }

    pub(super) fn forget(&mut self, photo: ImageId) {
        self.read.remove(&photo);
        self.reading = None;
        self.listing += 1;
    }

    fn start_reading(&mut self, wanted: Vec<(ImageId, PathBuf)>) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let asked = wanted.iter().map(|&(photo, _)| photo).collect();
        let stop_asked = cancelled.clone();
        let (listing, post, gate) = (self.listing, self.arrivals.post(), self.gate.clone());
        #[cfg(test)]
        let files_read = self.files_read.clone();
        let started = std::thread::Builder::new()
            .name("preview-sizes".into())
            .spawn(move || {
                for (photo, path) in wanted {
                    gate.wait_while_held();
                    if stop_asked.load(Ordering::Relaxed) {
                        return;
                    }
                    let size = read_preview_only_size(&path);
                    #[cfg(test)]
                    files_read.fetch_add(1, Ordering::SeqCst);
                    post.send((listing, photo, size));
                }
            });
        match started {
            Ok(_) => self.reading = Some(Reading { asked, cancelled }),
            Err(error) => eprintln!("preview sizes: {error}"),
        }
    }
}

impl Photos {
    // The outer `None` is a size not yet known.
    pub(in crate::state) fn preview_only_size(&self, index: usize) -> Option<PreviewOnlySize> {
        let photo = self.records.get(index)?.id;
        let fully_read = self
            .shooting_info
            .get(&photo)
            .filter(|_| !self.partly_known_shooting_info.contains(&photo));
        match fully_read {
            Some(info) => Some(info.preview_only_size),
            None => self.preview_sizes.read.get(&photo).copied(),
        }
    }

    // Reads those of `wanted` that are not known, and drops what else was being read.
    pub(in crate::state) fn read_preview_sizes_of(&mut self, wanted: &[usize]) {
        let unknown: Vec<usize> = wanted
            .iter()
            .copied()
            .filter(|&index| self.preview_only_size(index).is_none())
            .collect();
        if unknown.is_empty() {
            self.preview_sizes.reading = None;
            return;
        }
        let records = &self.records;
        let is_under_way = self.preview_sizes.reading.as_ref().is_some_and(|reading| {
            unknown
                .iter()
                .all(|&index| reading.asked.contains(&records[index].id))
        });
        if is_under_way {
            return;
        }
        let files = unknown
            .iter()
            .map(|&index| (records[index].id, records[index].path.clone()))
            .collect();
        self.preview_sizes.start_reading(files);
    }

    pub(in crate::state) fn wake_preview_sizes_through(&self, waker: Waker) {
        self.preview_sizes.arrivals.wake_through(waker);
    }

    pub(in crate::state) fn take_preview_sizes(&mut self) -> bool {
        let arrived = self.preview_sizes.arrivals.take();
        let any_arrived = !arrived.is_empty();
        for (listing, photo, size) in arrived {
            if listing == self.preview_sizes.listing {
                self.preview_sizes.read.insert(photo, size);
            }
        }
        any_arrived
    }

    #[cfg(test)]
    pub(crate) fn preview_size_gate(&self) -> WorkGate {
        self.preview_sizes.gate.clone()
    }

    #[cfg(test)]
    pub(crate) fn preview_sizes_read_from_disk(&self) -> usize {
        self.preview_sizes.files_read.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn is_reading_preview_sizes(&self) -> bool {
        self.preview_sizes.reading.is_some()
    }
}
