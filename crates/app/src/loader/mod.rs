mod facts_scan;
mod folder_covers;
mod forgettings;
mod histograms;
mod loupe;
mod peaking;
mod previews;
mod thumbnails;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use photorig_core::Orientation;
use rune::Waker;

use crate::contained_panic::StoppedUnexpectedly;
use crate::detail_region::PixelBounds;
use crate::error::{AppError, CannotShow, describe};
use crate::facts::CaptureFacts;
use crate::histogram::{Histogram, PictureKind};
use crate::library::Item;
use crate::work_gate::WorkGate;
use forgettings::{Asked, Forgettings};

pub(crate) use folder_covers::{CoverRequest, CoverTiles, FolderCovers, KnownCaptureTimes};
pub(crate) use histograms::HistogramRequest;
pub(crate) use loupe::{LoupeRequest, LoupeResolution, LoupeTextures, SCREEN_EDGE};
pub(crate) use peaking::MarksPriority;
pub(crate) use thumbnails::{ThumbnailCache, thumbnail_edge_covering};

const LOUPE_WORKERS: usize = 3;
const MOST_THUMBNAIL_WORKERS: usize = 6;

#[derive(Debug)]
pub(crate) enum LoaderEvent {
    DetailDecoded {
        index: usize,
        full_size: (u32, u32),
        bounds: PixelBounds,
    },
    Failed {
        index: usize,
        reason: String,
    },
    UnreadableChanged,
    VideoRead,
    MarksMade,
    FactsRead(Vec<ReadFacts>),
    PictureShapeChanged,
    HistogramComputed {
        index: usize,
        histogram: Box<Histogram>,
        kind: PictureKind,
    },
}

impl LoaderEvent {
    fn is_about(&self, photo_index: usize) -> bool {
        match self {
            LoaderEvent::DetailDecoded { index, .. }
            | LoaderEvent::Failed { index, .. }
            | LoaderEvent::HistogramComputed { index, .. } => *index == photo_index,
            LoaderEvent::UnreadableChanged
            | LoaderEvent::VideoRead
            | LoaderEvent::MarksMade
            | LoaderEvent::FactsRead(_)
            | LoaderEvent::PictureShapeChanged => false,
        }
    }
}

#[derive(Debug)]
pub(crate) struct ReadFacts {
    pub(crate) index: usize,
    pub(crate) facts: CaptureFacts,
    pub(crate) file_size: u64,
}

pub(crate) struct ThumbnailStats {
    pub(crate) decoded: usize,
    pub(crate) failed: usize,
    pub(crate) mean_decode_time: Duration,
}

#[derive(Clone, Copy)]
struct VideoFacts {
    length: Option<Duration>,
    picture_size: Option<(u32, u32)>,
}

struct Shared {
    items: RwLock<Vec<Item>>,
    previews: Mutex<previews::Previews>,
    forgettings: Forgettings,
    unreadable: Mutex<HashSet<usize>>,
    cannot_show: Mutex<HashMap<usize, CannotShow>>,
    videos: Mutex<HashMap<usize, VideoFacts>>,
    thumbnails: thumbnails::Queue,
    loupe: loupe::Queue,
    histograms: histograms::Queue,
    events: Mutex<QueuedEvents>,
    facts_to_read: Vec<usize>,
    facts_gate: WorkGate,
    thumbnail_gate: WorkGate,
    loupe_render_gate: WorkGate,
    histogram_gate: WorkGate,
    waker: OnceLock<Waker>,
    closed: AtomicBool,
    decoded: AtomicUsize,
    decode_microseconds: AtomicU64,
    failed: AtomicUsize,
}

impl Shared {
    fn item(&self, index: usize) -> Option<Item> {
        self.items
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(index)
            .cloned()
    }

    fn change_items(&self, change: impl FnOnce(&mut Vec<Item>)) {
        change(
            &mut self
                .items
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
    }

    fn mark_unreadable(&self, index: usize) -> bool {
        lock(&self.unreadable).insert(index)
    }

    fn show_as_unreadable(&self, asked: Asked) {
        self.forgettings.unless_forgotten_since(asked, || {
            if self.mark_unreadable(asked.index) {
                self.publish(LoaderEvent::UnreadableChanged);
            }
        });
    }

    fn show_as_readable(&self, asked: Asked) {
        self.forgettings.unless_forgotten_since(asked, || {
            if self.clear_unreadable(asked.index) {
                self.publish(LoaderEvent::UnreadableChanged);
            }
        });
    }

    fn report_a_stopped_decode(&self, asked: Asked, stopped: StoppedUnexpectedly) {
        self.show_as_unreadable(asked);
        self.report_failure(asked, stopped.to_string());
    }

    fn report_failure(&self, asked: Asked, reason: String) {
        let index = asked.index;
        self.publish_unless_forgotten(asked, LoaderEvent::Failed { index, reason });
    }

    fn clear_unreadable(&self, index: usize) -> bool {
        lock(&self.cannot_show).remove(&index);
        lock(&self.unreadable).remove(&index)
    }

    fn mark_as_not_shown(&self, asked: Asked, why: CannotShow) {
        self.forgettings.unless_forgotten_since(asked, || {
            lock(&self.cannot_show).insert(asked.index, why);
            if self.mark_unreadable(asked.index) {
                self.publish(LoaderEvent::UnreadableChanged);
            }
        });
    }

    fn report_a_failed_decode(&self, asked: Asked, error: &AppError) {
        match error.cannot_show() {
            Some(why) => self.mark_as_not_shown(asked, why),
            None => self.report_failure(asked, describe(error)),
        }
    }

    fn publish_thumbnail_shape_changed_once_per_drain(&self) {
        let newly_queued = lock(&self.events).queue_thumbnail_shape_changed();
        if newly_queued {
            self.wake();
        }
    }

    fn publish_unless_forgotten(&self, asked: Asked, event: LoaderEvent) {
        self.forgettings
            .unless_forgotten_since(asked, || self.publish(event));
    }

    fn publish(&self, event: LoaderEvent) {
        lock(&self.events).events.push(event);
        self.wake();
    }

    fn wake(&self) {
        if let Some(wake) = self.waker.get() {
            wake()
        }
    }
}

#[derive(Default)]
struct QueuedEvents {
    events: Vec<LoaderEvent>,
    thumbnail_shape_changed_queued: bool,
}

impl QueuedEvents {
    fn queue_thumbnail_shape_changed(&mut self) -> bool {
        let newly_queued = !self.thumbnail_shape_changed_queued;
        if newly_queued {
            self.thumbnail_shape_changed_queued = true;
            self.events.push(LoaderEvent::PictureShapeChanged);
        }
        newly_queued
    }

    fn drop_those_about(&mut self, photo_index: usize) {
        self.events.retain(|event| !event.is_about(photo_index));
    }

    fn drain(&mut self) -> Vec<LoaderEvent> {
        self.thumbnail_shape_changed_queued = false;
        std::mem::take(&mut self.events)
    }
}

fn lock<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) struct Loader {
    shared: Arc<Shared>,
    decode_inline: bool,
}

impl Loader {
    pub(crate) fn new(items: Arc<[Item]>, decode_inline: bool) -> Self {
        let every_file = indices_of_files(&items);
        Self::reading_facts_of(items, decode_inline, every_file, &WorkGate::default())
    }

    pub(crate) fn reading_facts_of(
        items: Arc<[Item]>,
        decode_inline: bool,
        facts_to_read: Vec<usize>,
        facts_gate: &WorkGate,
    ) -> Self {
        let shared = Arc::new(Shared {
            items: RwLock::new(items.to_vec()),
            previews: Mutex::default(),
            forgettings: Forgettings::default(),
            unreadable: Mutex::default(),
            cannot_show: Mutex::default(),
            videos: Mutex::default(),
            thumbnails: thumbnails::Queue::default(),
            loupe: loupe::Queue::default(),
            histograms: histograms::Queue::default(),
            events: Mutex::default(),
            facts_to_read,
            facts_gate: facts_gate.clone(),
            thumbnail_gate: WorkGate::default(),
            loupe_render_gate: WorkGate::default(),
            histogram_gate: WorkGate::default(),
            waker: OnceLock::new(),
            closed: AtomicBool::new(false),
            decoded: AtomicUsize::new(0),
            decode_microseconds: AtomicU64::new(0),
            failed: AtomicUsize::new(0),
        });
        let decode_inline = decode_inline || !started_workers(&shared);
        if decode_inline {
            facts_scan::scan(&shared);
        }
        Self {
            shared,
            decode_inline,
        }
    }

    pub(crate) fn append(&self, item: Item) {
        self.shared.change_items(|items| items.push(item));
    }

    pub(crate) fn is_unreadable(&self, index: usize) -> bool {
        lock(&self.shared.unreadable).contains(&index)
    }

    pub(crate) fn cannot_show(&self, index: usize) -> Option<CannotShow> {
        lock(&self.shared.cannot_show).get(&index).cloned()
    }

    pub(crate) fn forget_unreadable(&self, index: usize) {
        self.shared.clear_unreadable(index);
    }

    pub(crate) fn video_length(&self, index: usize) -> Option<Duration> {
        lock(&self.shared.videos).get(&index)?.length
    }

    pub(crate) fn video_picture_size(&self, index: usize) -> Option<(u32, u32)> {
        lock(&self.shared.videos).get(&index)?.picture_size
    }

    pub(crate) fn items(&self) -> Arc<[Item]> {
        let items = self.shared.items.read();
        items
            .unwrap_or_else(PoisonError::into_inner)
            .as_slice()
            .into()
    }

    pub(crate) fn replace(&self, index: usize, replacement: Item) {
        self.shared.change_items(|items| {
            if let Some(item) = items.get_mut(index) {
                *item = replacement;
            }
        });
        self.shared.loupe.forget_decoded_full(index);
        lock(&self.shared.videos).remove(&index);
    }

    pub(crate) fn forget(&self, index: usize) {
        self.shared.forgettings.add(index);
        lock(&self.shared.events).drop_those_about(index);
        self.shared.clear_unreadable(index);
        lock(&self.shared.previews).forget(index);
        self.shared.loupe.forget_decoded_full(index);
        lock(&self.shared.videos).remove(&index);
    }

    pub(crate) fn offer_preview(&self, index: usize, jpeg: Vec<u8>, orientation: Orientation) {
        let preview = previews::IngestPreview {
            jpeg: jpeg.into(),
            orientation,
        };
        lock(&self.shared.previews).keep(index, preview);
    }

    pub(crate) fn decodes_inline(&self) -> bool {
        self.decode_inline
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        self.shared.waker.set(waker).ok();
    }

    #[cfg(test)]
    pub(crate) fn hold_thumbnail_decodes(&self) {
        self.shared.thumbnail_gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn thumbnail_decodes_arrived(&self) -> usize {
        self.shared.thumbnail_gate.arrivals()
    }

    #[cfg(test)]
    pub(crate) fn release_thumbnail_decodes(&self) {
        self.shared.thumbnail_gate.release();
    }

    #[cfg(test)]
    pub(crate) fn hold_loupe_renders(&self) {
        self.shared.loupe_render_gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn release_loupe_renders(&self) {
        self.shared.loupe_render_gate.release();
    }

    #[cfg(test)]
    pub(crate) fn release_thumbnail_decodes_into_a_panic(&self) {
        self.shared.thumbnail_gate.release_into_a_panic();
    }

    #[cfg(test)]
    pub(crate) fn loupe_requests_not_started(&self) -> usize {
        self.shared.loupe.not_started_count()
    }

    #[cfg(test)]
    pub(crate) fn hold_compare_and_zoom_decodes(&self) -> std::sync::MutexGuard<'_, ()> {
        self.shared.loupe.hold_compare_and_zoom_decodes()
    }

    pub(crate) fn take_events(&self) -> Vec<LoaderEvent> {
        lock(&self.shared.events).drain()
    }

    pub(crate) fn want_loupe(&self, requests: &[LoupeRequest]) {
        if self.decode_inline {
            self.shared.loupe.note_wanted(requests);
            for request in requests.iter().filter(|request| request.is_new) {
                let asked = self.shared.forgettings.asked_now(request.index);
                loupe::decode_into(&self.shared, asked, request);
            }
            while let Some(job) = self.shared.loupe.next_marks_job() {
                peaking::make_marks(&self.shared, &job);
            }
            return;
        }
        self.shared
            .loupe
            .replace(requests, &self.shared.forgettings);
    }

    pub(crate) fn want_histogram(&self, request: HistogramRequest) {
        match self.decode_inline {
            true => {
                let asked = self.shared.forgettings.asked_now(request.index);
                histograms::compute_into(&self.shared, asked, &request);
            }
            false => self
                .shared
                .histograms
                .want(request, &self.shared.forgettings),
        }
    }

    pub(crate) fn thumbnails_outstanding(&self) -> usize {
        self.shared.thumbnails.outstanding()
    }

    pub(crate) fn thumbnail_stats(&self) -> ThumbnailStats {
        let decoded = self.shared.decoded.load(Ordering::Relaxed);
        let microseconds = self.shared.decode_microseconds.load(Ordering::Relaxed);
        ThumbnailStats {
            decoded,
            failed: self.shared.failed.load(Ordering::Relaxed),
            mean_decode_time: Duration::from_micros(
                microseconds.checked_div(decoded as u64).unwrap_or(0),
            ),
        }
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.shared.thumbnails.close();
        self.shared.loupe.close();
        self.shared.histograms.close();
    }
}

pub(crate) fn indices_of_files(items: &[Item]) -> Vec<usize> {
    (items.iter().enumerate())
        .filter(|(_, item)| matches!(item, Item::File { .. }))
        .map(|(index, _)| index)
        .collect()
}

fn started_workers(shared: &Arc<Shared>) -> bool {
    match start_workers(shared) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("{}; decoding on the UI thread", describe(&error));
            false
        }
    }
}

fn start_workers(shared: &Arc<Shared>) -> Result<(), AppError> {
    let cores = std::thread::available_parallelism().map_or(4, |count| count.get());
    for number in 0..cores.saturating_sub(2).clamp(1, MOST_THUMBNAIL_WORKERS) {
        spawn_worker(format!("thumbnail-{number}"), shared, thumbnails::work)?;
    }
    for number in 0..LOUPE_WORKERS {
        spawn_worker(format!("loupe-{number}"), shared, loupe::work)?;
    }
    // Large TIFF, PNG and Photoshop files have threads of their own, so no other photo waits.
    spawn_worker(
        "large-thumbnail".into(),
        shared,
        thumbnails::work_on_large_pictures,
    )?;
    spawn_worker("large-loupe".into(), shared, loupe::work_on_large_pictures)?;
    // One, so that only one full-size picture is in memory for marking at a time.
    spawn_worker("focus-peaking".into(), shared, peaking::work)?;
    spawn_worker("histogram".into(), shared, histograms::work)?;
    spawn_worker("capture-facts".into(), shared, facts_scan::scan)
}

fn spawn_worker(name: String, shared: &Arc<Shared>, work: fn(&Shared)) -> Result<(), AppError> {
    let shared = shared.clone();
    std::thread::Builder::new()
        .name(name)
        .spawn(move || work(&shared))
        .map_err(|source| AppError::SpawnWorkerThread { source })?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Instant;

    use super::*;

    pub(crate) fn synthetic_items(count: u32) -> Arc<[Item]> {
        (0..count).map(Item::Synthetic).collect()
    }

    pub(crate) fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "timed out: {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
