mod loupe;
mod thumbnails;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use rune::Waker;

use crate::error::{AppError, describe};
use crate::library::Item;

pub(crate) use loupe::{LoupeRequest, LoupeTextures, SCREEN_EDGE};
pub(crate) use thumbnails::ThumbnailCache;

const LOUPE_WORKERS: usize = 3;
const MOST_THUMBNAIL_WORKERS: usize = 6;

#[derive(Debug)]
pub(crate) enum LoupeEvent {
    FullDecoded {
        index: usize,
        width: u32,
        height: u32,
    },
    Failed {
        index: usize,
        reason: String,
    },
}

pub(crate) struct ThumbnailStats {
    pub(crate) decoded: usize,
    pub(crate) failed: usize,
    pub(crate) mean_decode_time: Duration,
}

struct Shared {
    items: Arc<[Item]>,
    thumbnails: thumbnails::Queue,
    loupe: loupe::Queue,
    events: Mutex<Vec<LoupeEvent>>,
    waker: OnceLock<Waker>,
    decoded: AtomicUsize,
    decode_microseconds: AtomicU64,
    failed: AtomicUsize,
}

impl Shared {
    fn publish(&self, event: LoupeEvent) {
        lock(&self.events).push(event);
        if let Some(wake) = self.waker.get() {
            wake()
        }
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
        let shared = Arc::new(Shared {
            items,
            thumbnails: thumbnails::Queue::default(),
            loupe: loupe::Queue::default(),
            events: Mutex::default(),
            waker: OnceLock::new(),
            decoded: AtomicUsize::new(0),
            decode_microseconds: AtomicU64::new(0),
            failed: AtomicUsize::new(0),
        });
        if decode_inline {
            return Self {
                shared,
                decode_inline,
            };
        }
        match start_workers(&shared) {
            Ok(()) => Self {
                shared,
                decode_inline: false,
            },
            Err(error) => {
                eprintln!("{}; decoding on the UI thread", describe(&error));
                Self {
                    shared,
                    decode_inline: true,
                }
            }
        }
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        self.shared.waker.set(waker).ok();
    }

    pub(crate) fn take_events(&self) -> Vec<LoupeEvent> {
        std::mem::take(&mut lock(&self.shared.events))
    }

    pub(crate) fn want_loupe(&self, requests: &[LoupeRequest]) {
        if self.decode_inline {
            for request in requests.iter().filter(|request| request.is_new) {
                loupe::decode_into(&self.shared, request.index, &request.textures, || true);
            }
            return;
        }
        self.shared.loupe.replace(requests);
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
        self.shared.thumbnails.close();
        self.shared.loupe.close();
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
    Ok(())
}

fn spawn_worker(name: String, shared: &Arc<Shared>, work: fn(&Shared)) -> Result<(), AppError> {
    let shared = shared.clone();
    std::thread::Builder::new()
        .name(name)
        .spawn(move || work(&shared))
        .map_err(|source| AppError::SpawnDecodeThread { source })?;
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
                started.elapsed() < Duration::from_secs(20),
                "timed out: {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
