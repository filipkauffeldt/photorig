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

use rune::{Pixels, Waker};

use crate::decode::{self, Item, Rgba};

const LOUPE_WORKERS: usize = 3;
/// Longest edge of the fit-to-window copy: a 1280 pt window on a 2x display.
pub const SCREEN_EDGE: u32 = 2560;

/// The two textures of one loupe image.
#[derive(Clone, Default)]
pub struct LoupeSlot {
    /// The quick preview, then a screen-size copy of the full picture.
    pub fit: Pixels,
    /// Every pixel, for 100%. Uploaded to the GPU only when drawn.
    pub full: Pixels,
}

/// News about a loupe image, for `poll`. Pictures need none to appear (their handles wake the
/// window); this is for what the view must know, such as the size 100% zoom lays out.
#[derive(Debug)]
pub enum LoupeEvent {
    /// The full image was decoded and is in its slot.
    Full {
        index: usize,
        width: u32,
        height: u32,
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
    pending: Vec<(usize, LoupeSlot)>,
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
    waker: OnceLock<Waker>,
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
        let shared = Arc::new(Shared {
            items,
            thumbs: Mutex::default(),
            thumbs_ready: Condvar::new(),
            loupe: Mutex::default(),
            loupe_ready: Condvar::new(),
            events: Mutex::default(),
            waker: OnceLock::new(),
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
    pub fn want_loupe(&self, images: &[(usize, LoupeSlot, bool)]) {
        if self.inline {
            for (index, slot, fresh) in images {
                if *fresh {
                    decode_loupe(&self.shared, *index, slot, || true);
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
            .map(|(i, slot, _)| (*i, slot.clone()))
            .collect();
        drop(queue);
        self.shared.loupe_ready.notify_all();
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
        let (index, slot) = {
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
        decode_loupe(shared, index, &slot, || {
            lock(&shared.loupe).wanted.contains(&index)
        });
    }
}

/// The quick preview, then the full picture, unless the cursor has moved on in between.
fn decode_loupe(shared: &Shared, index: usize, slot: &LoupeSlot, still_wanted: impl Fn() -> bool) {
    let item = &shared.items[index];
    let result = (|| -> anyhow::Result<()> {
        if let Some(preview) = item.preview()? {
            slot.fit.set(preview.width, preview.height, preview.data);
        }
        if !still_wanted() {
            return Ok(());
        }
        let full = item.full()?;
        let (width, height) = (full.width, full.height);
        // Two textures rather than one with mipmaps: fit-to-window gets a screen-size copy, and
        // 100% draws one texel per pixel, which needs none.
        let screen = decode::downscale(&full, SCREEN_EDGE);
        slot.fit.set(screen.width, screen.height, screen.data);
        slot.full.set(width, height, full.data);
        shared.push(LoupeEvent::Full {
            index,
            width,
            height,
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
    fn a_loupe_image_arrives_at_screen_and_full_size() {
        let loader = Loader::new(synthetic(1), false);
        let slot = LoupeSlot::default();

        loader.want_loupe(&[(0, slot.clone(), true)]);

        let mut events = Vec::new();
        wait_for("full image", || {
            events.extend(loader.take_events());
            !events.is_empty()
        });
        assert!(matches!(
            events[0],
            LoupeEvent::Full {
                index: 0,
                width: 6048,
                height: 4024
            }
        ));
        assert_eq!(slot.fit.size(), (SCREEN_EDGE, 1704));
        assert_eq!(slot.full.size(), (6048, 4024));
    }
}
