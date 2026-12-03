use std::collections::HashSet;
use std::sync::{Condvar, Mutex};

use cull_preview::RgbaImage;
use rune::Pixels;

use super::{LoaderEvent, Shared, lock};
use crate::decode;
use crate::error::{AppError, describe};
use crate::library::Item;

pub(crate) const SCREEN_EDGE: u32 = 2560;

#[derive(Clone, Default)]
pub(crate) struct LoupeTextures {
    pub(crate) screen: Pixels,
    pub(crate) full: Pixels,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoupeResolution {
    Screen,
    Full,
}

#[derive(Clone)]
pub(crate) struct LoupeRequest {
    pub(crate) index: usize,
    pub(crate) textures: LoupeTextures,
    pub(crate) resolution: LoupeResolution,
    pub(crate) is_new: bool,
}

#[derive(Default)]
struct Pending {
    in_priority_order: Vec<LoupeRequest>,
    wanted: HashSet<usize>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: Mutex<Pending>,
    ready: Condvar,
}

impl Queue {
    pub(super) fn replace(&self, requests: &[LoupeRequest]) {
        let mut pending = lock(&self.pending);
        let not_started: HashSet<usize> = pending
            .in_priority_order
            .iter()
            .map(|request| request.index)
            .collect();
        pending.wanted = requests.iter().map(|request| request.index).collect();
        pending.in_priority_order = requests
            .iter()
            .filter(|request| request.is_new || not_started.contains(&request.index))
            .cloned()
            .collect();
        drop(pending);
        self.ready.notify_all();
    }

    fn take_first(&self) -> Option<LoupeRequest> {
        let mut pending = lock(&self.pending);
        loop {
            if pending.closed {
                return None;
            }
            if !pending.in_priority_order.is_empty() {
                return Some(pending.in_priority_order.remove(0));
            }
            pending = self
                .ready
                .wait(pending)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn still_wants(&self, index: usize) -> bool {
        lock(&self.pending).wanted.contains(&index)
    }

    pub(super) fn close(&self) {
        lock(&self.pending).closed = true;
        self.ready.notify_all();
    }
}

pub(super) fn work(shared: &Shared) {
    while let Some(request) = shared.loupe.take_first() {
        decode_into(shared, &request, || shared.loupe.still_wants(request.index));
    }
}

pub(super) fn decode_into(
    shared: &Shared,
    request: &LoupeRequest,
    still_wanted: impl Fn() -> bool,
) {
    let index = request.index;
    let Some(item) = shared.item(index) else {
        return;
    };
    let outcome = match request.resolution {
        LoupeResolution::Screen => show_screen_size(&item, &request.textures).map(|()| None),
        LoupeResolution::Full => show_preview_then_full(&item, &request.textures, still_wanted),
    };
    match outcome {
        Ok(Some((width, height))) => shared.publish(LoaderEvent::FullDecoded {
            index,
            width,
            height,
        }),
        Ok(None) => shared.publish(LoaderEvent::PictureShapeChanged),
        Err(error) => shared.publish(LoaderEvent::Failed {
            index,
            reason: describe(&error),
        }),
    }
}

pub(super) fn screen_picture(item: &Item) -> Result<RgbaImage, AppError> {
    match item.preview()? {
        Some(preview) => Ok(preview),
        None => decode::scaled_copy(&item.full()?, SCREEN_EDGE),
    }
}

fn show_screen_size(item: &Item, textures: &LoupeTextures) -> Result<(), AppError> {
    let screen = screen_picture(item)?;
    textures
        .screen
        .set(screen.width, screen.height, screen.pixels);
    Ok(())
}

fn show_preview_then_full(
    item: &Item,
    textures: &LoupeTextures,
    still_wanted: impl Fn() -> bool,
) -> Result<Option<(u32, u32)>, AppError> {
    if let Some(preview) = item.preview()? {
        textures
            .screen
            .set(preview.width, preview.height, preview.pixels);
    }
    if !still_wanted() {
        return Ok(None);
    }
    let full = item.full()?;
    let full_size = (full.width, full.height);
    let screen = decode::scaled_copy(&full, SCREEN_EDGE)?;
    textures
        .screen
        .set(screen.width, screen.height, screen.pixels);
    textures.full.set(full.width, full.height, full.pixels);
    Ok(Some(full_size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::Loader;
    use crate::loader::tests::{synthetic_items, wait_until};

    #[test]
    fn delivers_a_screen_sized_and_a_full_texture() {
        let loader = Loader::new(synthetic_items(1), false);
        let textures = LoupeTextures::default();

        loader.want_loupe(&[LoupeRequest {
            index: 0,
            textures: textures.clone(),
            resolution: LoupeResolution::Full,
            is_new: true,
        }]);

        let mut events = Vec::new();
        wait_until("full image", || {
            events.extend(
                loader
                    .take_events()
                    .into_iter()
                    .filter(|event| matches!(event, LoaderEvent::FullDecoded { .. })),
            );
            !events.is_empty()
        });
        assert!(matches!(
            events[0],
            LoaderEvent::FullDecoded {
                index: 0,
                width: 6048,
                height: 4024
            }
        ));
        assert_eq!(textures.screen.size(), (SCREEN_EDGE, 1703));
        assert_eq!(textures.full.size(), (6048, 4024));
    }
}
