//! Decode threads and the handles they fill.
//!
//! The UI never waits and never re-renders for a thumbnail: it hands a [`Pixels`] handle to the
//! element and to the loader, and a worker `set`s it when the decode finishes, which wakes only
//! the windows showing it. Dropping the handle drops the memory.
//!
//! `rune::Latest` keeps only the newest request, so it can't drive a grid of thumbnails; these
//! are plain queues with priorities instead.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use rune::{ImageCache, Pixels, Waker};

use crate::decode::{Item, Rgba};

const LOUPE_WORKERS: usize = 3;

/// News about a loupe image, for `poll`. Thumbnails need none: their handles wake the window.
#[derive(Debug)]
pub enum LoupeEvent {
    /// The medium-size preview is showing.
    Preview {
        index: usize,
        took: Duration,
    },
    /// The full image was decoded; its mipmaps follow into the handle.
    Full {
        index: usize,
        width: u32,
        height: u32,
        took: Duration,
    },
    Failed {
        index: usize,
        error: String,
    },
}

#[derive(Default)]
struct ThumbQueue {
    pending: HashMap<usize, Pixels>,
    /// The middle of what's visible: the nearest pending thumbnail decodes first.
    focus: usize,
    running: usize,
    closed: bool,
}

#[derive(Default)]
struct LoupeQueue {
    /// In decode order.
    pending: Vec<(usize, Pixels)>,
    wanted: HashSet<usize>,
    closed: bool,
}

struct Shared {
    items: Arc<[Item]>,
    thumbs: Mutex<ThumbQueue>,
    thumbs_ready: Condvar,
    loupe: Mutex<LoupeQueue>,
    loupe_ready: Condvar,
    events: Mutex<Vec<LoupeEvent>>,
    waker: Arc<OnceLock<Waker>>,
    /// Builds mipmaps off the UI thread, so a 24 MP image draws cleanly fit-to-window.
    mips: ImageCache,
    decoded: AtomicUsize,
    decode_micros: AtomicU64,
    failed: AtomicUsize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct Loader {
    shared: Arc<Shared>,
    /// Decode on the caller's thread: for headless snapshots, which draw their first frame
    /// before any worker could answer.
    inline: bool,
}

impl Loader {
    pub fn new(items: Arc<[Item]>, inline: bool) -> Self {
        let waker: Arc<OnceLock<Waker>> = Arc::default();
        // The window's waker arrives in `setup`, after the first requests may have been made.
        let forward: Waker = {
            let waker = waker.clone();
            Arc::new(move || {
                if let Some(wake) = waker.get() {
                    wake()
                }
            })
        };
        let shared = Arc::new(Shared {
            items,
            thumbs: Mutex::default(),
            thumbs_ready: Condvar::new(),
            loupe: Mutex::default(),
            loupe_ready: Condvar::new(),
            events: Mutex::default(),
            waker,
            mips: ImageCache::new(forward),
            decoded: AtomicUsize::new(0),
            decode_micros: AtomicU64::new(0),
            failed: AtomicUsize::new(0),
        });
        if !inline {
            let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
            for i in 0..cores.saturating_sub(2).clamp(1, 6) {
                spawn(format!("thumb-{i}"), shared.clone(), thumb_worker);
            }
            for i in 0..LOUPE_WORKERS {
                spawn(format!("loupe-{i}"), shared.clone(), loupe_worker);
            }
        }
        Self { shared, inline }
    }

    pub fn set_waker(&self, waker: Waker) {
        self.shared.waker.set(waker).ok();
    }

    fn request_thumb(&self, index: usize, pixels: Pixels) {
        if self.inline {
            decode_thumb(&self.shared, index, &pixels);
            return;
        }
        lock(&self.shared.thumbs).pending.insert(index, pixels);
        self.shared.thumbs_ready.notify_one();
    }

    /// Replaces the loupe's work list. `images` is in priority order; `fresh` marks the ones
    /// not asked for before.
    pub fn want_loupe(&self, images: &[(usize, Pixels, bool)]) {
        if self.inline {
            for (index, pixels, fresh) in images {
                if *fresh {
                    self.decode_inline(*index, pixels);
                }
            }
            return;
        }
        let mut queue = lock(&self.shared.loupe);
        let waiting: HashSet<usize> = queue.pending.iter().map(|(i, _)| *i).collect();
        queue.wanted = images.iter().map(|(i, ..)| *i).collect();
        queue.pending = images
            .iter()
            .filter(|(i, _, fresh)| *fresh || waiting.contains(i))
            .map(|(i, pixels, _)| (*i, pixels.clone()))
            .collect();
        drop(queue);
        self.shared.loupe_ready.notify_all();
    }

    fn decode_inline(&self, index: usize, pixels: &Pixels) {
        let started = Instant::now();
        match self.shared.items[index].full() {
            Ok(image) => {
                let (width, height) = (image.width, image.height);
                self.shared
                    .mips
                    .rgba_into(pixels, width, height, image.data);
                // Mipmaps build on Rune's decode threads; a snapshot needs them now.
                while pixels.size() != (width, height) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                self.shared.push(LoupeEvent::Full {
                    index,
                    width,
                    height,
                    took: started.elapsed(),
                });
            }
            Err(error) => self.shared.push(LoupeEvent::Failed {
                index,
                error: format!("{error:#}"),
            }),
        }
    }

    pub fn take_events(&self) -> Vec<LoupeEvent> {
        std::mem::take(&mut lock(&self.shared.events))
    }

    /// Thumbnails queued or decoding.
    pub fn thumbs_outstanding(&self) -> usize {
        let queue = lock(&self.shared.thumbs);
        queue.pending.len() + queue.running
    }

    /// `(decoded, failed, mean decode time)` of thumbnails so far.
    pub fn thumb_stats(&self) -> (usize, usize, Duration) {
        let decoded = self.shared.decoded.load(Ordering::Relaxed);
        let micros = self.shared.decode_micros.load(Ordering::Relaxed);
        let mean = Duration::from_micros(micros.checked_div(decoded as u64).unwrap_or(0));
        (decoded, self.shared.failed.load(Ordering::Relaxed), mean)
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        lock(&self.shared.thumbs).closed = true;
        lock(&self.shared.loupe).closed = true;
        self.shared.thumbs_ready.notify_all();
        self.shared.loupe_ready.notify_all();
    }
}

impl Shared {
    fn push(&self, event: LoupeEvent) {
        lock(&self.events).push(event);
        if let Some(wake) = self.waker.get() {
            wake()
        }
    }
}

fn spawn(name: String, shared: Arc<Shared>, work: fn(&Shared)) {
    std::thread::Builder::new()
        .name(name)
        .spawn(move || work(&shared))
        .expect("spawn a decode thread");
}

fn thumb_worker(shared: &Shared) {
    loop {
        let (index, pixels) = {
            let mut queue = lock(&shared.thumbs);
            loop {
                if queue.closed {
                    return;
                }
                let focus = queue.focus;
                if let Some(&index) = queue.pending.keys().min_by_key(|i| i.abs_diff(focus)) {
                    let pixels = queue.pending.remove(&index).expect("just found");
                    queue.running += 1;
                    break (index, pixels);
                }
                queue = shared
                    .thumbs_ready
                    .wait(queue)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        decode_thumb(shared, index, &pixels);
        lock(&shared.thumbs).running -= 1;
    }
}

fn decode_thumb(shared: &Shared, index: usize, pixels: &Pixels) {
    let started = Instant::now();
    match shared.items[index].thumbnail() {
        Ok(Rgba {
            width,
            height,
            data,
        }) => {
            shared
                .decode_micros
                .fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
            shared.decoded.fetch_add(1, Ordering::Relaxed);
            pixels.set(width, height, data);
        }
        Err(error) => {
            // The cell keeps its placeholder.
            shared.failed.fetch_add(1, Ordering::Relaxed);
            eprintln!("thumbnail {}: {error:#}", shared.items[index].name());
        }
    }
}

fn loupe_worker(shared: &Shared) {
    loop {
        let (index, pixels) = {
            let mut queue = lock(&shared.loupe);
            loop {
                if queue.closed {
                    return;
                }
                if !queue.pending.is_empty() {
                    break queue.pending.remove(0);
                }
                queue = shared
                    .loupe_ready
                    .wait(queue)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let started = Instant::now();
        let item = &shared.items[index];
        let result = (|| -> anyhow::Result<()> {
            if let Some(preview) = item.preview()? {
                pixels.set(preview.width, preview.height, preview.data);
                shared.push(LoupeEvent::Preview {
                    index,
                    took: started.elapsed(),
                });
            }
            // The cursor may have moved on while the preview decoded.
            if !lock(&shared.loupe).wanted.contains(&index) {
                return Ok(());
            }
            let full = item.full()?;
            let (width, height) = (full.width, full.height);
            shared.mips.rgba_into(&pixels, width, height, full.data);
            shared.push(LoupeEvent::Full {
                index,
                width,
                height,
                took: started.elapsed(),
            });
            Ok(())
        })();
        if let Err(error) = result {
            shared.push(LoupeEvent::Failed {
                index,
                error: format!("{error:#}"),
            });
        }
    }
}

/// The thumbnail handles currently held. Rows outside the retained range lose theirs, which
/// frees the pixels and lets Rune evict the texture slot.
#[derive(Default)]
pub struct ThumbCache {
    held: RefCell<HashMap<usize, Pixels>>,
}

impl ThumbCache {
    /// The handle for `index`, asking the loader to fill it if it is new. Takes `&self` because
    /// rows are built from `&State`.
    pub fn get(&self, index: usize, loader: &Loader) -> Pixels {
        if let Some(pixels) = self.held.borrow().get(&index) {
            return pixels.clone();
        }
        let pixels = Pixels::new();
        self.held.borrow_mut().insert(index, pixels.clone());
        loader.request_thumb(index, pixels.clone());
        pixels
    }

    pub fn peek(&self, index: usize) -> Option<Pixels> {
        self.held.borrow().get(&index).cloned()
    }

    /// Keeps what is within `margin` of `visible` and drops the rest, queued work included.
    pub fn retain_around(&self, visible: Range<usize>, margin: usize, loader: &Loader) {
        let keep = visible.start.saturating_sub(margin)..visible.end.saturating_add(margin);
        self.held.borrow_mut().retain(|i, _| keep.contains(i));
        let mut queue = lock(&loader.shared.thumbs);
        queue.focus = visible.start + visible.len() / 2;
        queue.pending.retain(|i, _| keep.contains(i));
    }

    /// `(handles, bytes of decoded pixels)`.
    pub fn usage(&self) -> (usize, usize) {
        let held = self.held.borrow();
        let bytes = held
            .values()
            .map(|p| {
                let (w, h) = p.size();
                w as usize * h as usize * 4
            })
            .sum();
        (held.len(), bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic(n: u32) -> Arc<[Item]> {
        (0..n).map(Item::Synthetic).collect()
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "timed out: {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn workers_fill_a_requested_thumbnail() {
        let loader = Loader::new(synthetic(4), false);
        let cache = ThumbCache::default();

        let pixels = cache.get(2, &loader);

        wait_for("thumbnail", || pixels.size() == (320, 213));
        assert_eq!(cache.usage(), (1, 320 * 213 * 4));
    }

    #[test]
    fn retaining_a_range_drops_handles_outside_it() {
        let loader = Loader::new(synthetic(100), true);
        let cache = ThumbCache::default();
        for i in 0..100 {
            cache.get(i, &loader);
        }

        cache.retain_around(50..60, 10, &loader);

        assert_eq!(cache.usage().0, 30);
        assert!(cache.peek(39).is_none() && cache.peek(40).is_some());
        assert!(cache.peek(69).is_some() && cache.peek(70).is_none());
    }

    #[test]
    fn a_loupe_image_gets_a_preview_then_the_full_picture() {
        let loader = Loader::new(synthetic(1), false);
        let pixels = Pixels::new();

        loader.want_loupe(&[(0, pixels.clone(), true)]);

        let mut events = Vec::new();
        wait_for("full image", || {
            events.extend(loader.take_events());
            pixels.size() == (6048, 4024)
                && events.iter().any(|e| matches!(e, LoupeEvent::Full { .. }))
        });
        assert!(matches!(events[0], LoupeEvent::Preview { index: 0, .. }));
    }
}
