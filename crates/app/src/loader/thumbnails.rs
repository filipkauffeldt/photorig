use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::sync::{Condvar, Mutex};
use std::time::Instant;

use rune::Pixels;

use super::{Loader, Shared, lock};
use crate::error::describe;

#[derive(Default)]
struct Pending {
    textures: HashMap<usize, Pixels>,
    focus: usize,
    running: usize,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: Mutex<Pending>,
    ready: Condvar,
}

impl Queue {
    fn push(&self, index: usize, texture: Pixels) {
        lock(&self.pending).textures.insert(index, texture);
        self.ready.notify_one();
    }

    fn take_nearest_to_focus(&self) -> Option<(usize, Pixels)> {
        let mut pending = lock(&self.pending);
        loop {
            if pending.closed {
                return None;
            }
            let focus = pending.focus;
            let nearest = pending
                .textures
                .keys()
                .copied()
                .min_by_key(|index| index.abs_diff(focus));
            if let Some(index) = nearest
                && let Some(texture) = pending.textures.remove(&index)
            {
                pending.running += 1;
                return Some((index, texture));
            }
            pending = self
                .ready
                .wait(pending)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn finish_one(&self) {
        lock(&self.pending).running -= 1;
    }

    fn keep_only(&self, kept: &Range<usize>, focus: usize) {
        let mut pending = lock(&self.pending);
        pending.focus = focus;
        pending.textures.retain(|index, _| kept.contains(index));
    }

    pub(super) fn outstanding(&self) -> usize {
        let pending = lock(&self.pending);
        pending.textures.len() + pending.running
    }

    pub(super) fn close(&self) {
        lock(&self.pending).closed = true;
        self.ready.notify_all();
    }
}

pub(super) fn work(shared: &Shared) {
    while let Some((index, texture)) = shared.thumbnails.take_nearest_to_focus() {
        decode_into(shared, index, &texture);
        shared.thumbnails.finish_one();
    }
}

fn decode_into(shared: &Shared, index: usize, texture: &Pixels) {
    let Some(item) = shared.items.get(index) else {
        return;
    };
    let started = Instant::now();
    match item.thumbnail() {
        Ok(image) => {
            let microseconds = started.elapsed().as_micros() as u64;
            shared
                .decode_microseconds
                .fetch_add(microseconds, Ordering::Relaxed);
            shared.decoded.fetch_add(1, Ordering::Relaxed);
            texture.set(image.width, image.height, image.pixels);
        }
        Err(error) => {
            shared.failed.fetch_add(1, Ordering::Relaxed);
            eprintln!("thumbnail {}: {}", item.name(), describe(&error));
        }
    }
}

pub(crate) struct CacheUsage {
    pub(crate) textures: usize,
    pub(crate) bytes: usize,
}

#[derive(Default)]
pub(crate) struct ThumbnailCache {
    held: RefCell<HashMap<usize, Pixels>>,
}

impl ThumbnailCache {
    pub(crate) fn texture(&self, index: usize, loader: &Loader) -> Pixels {
        if let Some(texture) = self.peek(index) {
            return texture;
        }
        let texture = Pixels::new();
        self.held.borrow_mut().insert(index, texture.clone());
        if loader.decode_inline {
            decode_into(&loader.shared, index, &texture);
        } else {
            loader.shared.thumbnails.push(index, texture.clone());
        }
        texture
    }

    pub(crate) fn peek(&self, index: usize) -> Option<Pixels> {
        self.held.borrow().get(&index).cloned()
    }

    pub(crate) fn retain_around(&self, visible: Range<usize>, margin: usize, loader: &Loader) {
        let kept = visible.start.saturating_sub(margin)..visible.end.saturating_add(margin);
        self.held
            .borrow_mut()
            .retain(|index, _| kept.contains(index));
        let focus = visible.start + visible.len() / 2;
        loader.shared.thumbnails.keep_only(&kept, focus);
    }

    pub(crate) fn usage(&self) -> CacheUsage {
        let held = self.held.borrow();
        let bytes = held
            .values()
            .map(|texture| {
                let (width, height) = texture.size();
                width as usize * height as usize * 4
            })
            .sum();
        CacheUsage {
            textures: held.len(),
            bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::tests::{synthetic_items, wait_until};

    #[test]
    fn workers_fill_a_requested_thumbnail() {
        let loader = Loader::new(synthetic_items(4), false);
        let cache = ThumbnailCache::default();

        let texture = cache.texture(2, &loader);

        wait_until("thumbnail", || texture.size() == (320, 213));
        assert_eq!(cache.usage().bytes, 320 * 213 * 4);
    }

    #[test]
    fn drops_textures_outside_the_retained_range() {
        let loader = Loader::new(synthetic_items(100), true);
        let cache = ThumbnailCache::default();
        for index in 0..100 {
            cache.texture(index, &loader);
        }

        cache.retain_around(50..60, 10, &loader);

        assert_eq!(cache.usage().textures, 30);
        assert!(cache.peek(39).is_none() && cache.peek(40).is_some());
        assert!(cache.peek(69).is_some() && cache.peek(70).is_none());
    }
}
