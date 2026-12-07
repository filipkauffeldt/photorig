use std::collections::HashSet;
use std::sync::{Condvar, Mutex};

use cull_preview::RgbaImage;
use rune::Pixels;

use super::{LoaderEvent, Shared, lock};
use crate::decode;
use crate::detail_region::{PixelBounds, Region, cropped, pixel_bounds};
use crate::error::{AppError, describe};
use crate::library::Item;

pub(crate) const SCREEN_EDGE: u32 = 2560;

#[derive(Clone, Default)]
pub(crate) struct LoupeTextures {
    pub(crate) screen: Pixels,
    pub(crate) full: Pixels,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LoupeResolution {
    Screen,
    Stage,
    Full,
    Detail(Region),
}

enum Shown {
    Preview,
    Full((u32, u32)),
    Detail {
        full_size: (u32, u32),
        bounds: PixelBounds,
    },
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
    compare_decoding: Mutex<()>,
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
        LoupeResolution::Screen => {
            let _one_compare_decode_at_a_time = lock(&shared.loupe.compare_decoding);
            show_screen_size(&item, &request.textures).map(|()| Shown::Preview)
        }
        LoupeResolution::Stage => {
            show_stage_size(&item, &request.textures).map(|()| Shown::Preview)
        }
        LoupeResolution::Full => show_preview_then_full(&item, &request.textures, still_wanted)
            .map(|full_size| full_size.map_or(Shown::Preview, Shown::Full)),
        LoupeResolution::Detail(region) => {
            let _one_compare_decode_at_a_time = lock(&shared.loupe.compare_decoding);
            show_detail(&item, &request.textures, &region)
        }
    };
    match outcome {
        Ok(Shown::Full((width, height))) => shared.publish(LoaderEvent::FullDecoded {
            index,
            width,
            height,
        }),
        Ok(Shown::Detail { full_size, bounds }) => shared.publish(LoaderEvent::DetailDecoded {
            index,
            full_size,
            bounds,
        }),
        Ok(Shown::Preview) => shared.publish(LoaderEvent::PictureShapeChanged),
        Err(error) => shared.publish(LoaderEvent::Failed {
            index,
            reason: describe(&error),
        }),
    }
}

pub(super) fn screen_picture(item: &Item) -> Result<RgbaImage, AppError> {
    match item.preview()? {
        Some(preview) => Ok(preview),
        None => screen_size_picture(item),
    }
}

fn screen_size_picture(item: &Item) -> Result<RgbaImage, AppError> {
    decode::scaled_copy(&item.full()?, SCREEN_EDGE)
}

fn show_stage_size(item: &Item, textures: &LoupeTextures) -> Result<(), AppError> {
    let stage = match item.preview()? {
        Some(preview) if covers_the_screen(&preview) => preview,
        _ => screen_size_picture(item)?,
    };
    textures.screen.set(stage.width, stage.height, stage.pixels);
    Ok(())
}

fn covers_the_screen(picture: &RgbaImage) -> bool {
    picture.width.max(picture.height) >= SCREEN_EDGE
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
    let shows_a_picture_already = textures.screen.size().0 > 0;
    if !shows_a_picture_already && let Some(preview) = item.preview()? {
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

fn show_detail(item: &Item, textures: &LoupeTextures, region: &Region) -> Result<Shown, AppError> {
    let full = item.full()?;
    if textures.screen.size().0 == 0 {
        let screen = decode::scaled_copy(&full, SCREEN_EDGE)?;
        textures
            .screen
            .set(screen.width, screen.height, screen.pixels);
    }
    let full_size = (full.width, full.height);
    let bounds = pixel_bounds(region, full_size);
    let detail = cropped(&full, bounds);
    drop(full);
    textures
        .full
        .set(detail.width, detail.height, detail.pixels);
    Ok(Shown::Detail { full_size, bounds })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::loader::Loader;
    use crate::loader::tests::wait_until;
    use crate::synthetic;

    fn wide_jpeg_in(folder: &Path, width: u32, height: u32) -> Item {
        let grey = RgbaImage {
            width,
            height,
            pixels: [90, 90, 90, 255].repeat((width * height) as usize),
        };
        let path = folder.join("wide.jpg");
        std::fs::write(&path, cull_preview::encode_jpeg(&grey, 60).unwrap()).unwrap();
        Item::File {
            path,
            companion: None,
            voice_memo: None,
        }
    }

    fn decode_in_full(photo: Item) -> (LoupeTextures, (u32, u32)) {
        let loader = Loader::new(vec![photo].into(), false);
        let textures = LoupeTextures::default();
        loader.want_loupe(&[LoupeRequest {
            index: 0,
            textures: textures.clone(),
            resolution: LoupeResolution::Full,
            is_new: true,
        }]);
        let mut decoded_sizes = Vec::new();
        wait_until("full image", || {
            decoded_sizes.extend(loader.take_events().into_iter().filter_map(
                |event| match event {
                    LoaderEvent::FullDecoded {
                        index: 0,
                        width,
                        height,
                    } => Some((width, height)),
                    _ => None,
                },
            ));
            !decoded_sizes.is_empty()
        });
        (textures, decoded_sizes[0])
    }

    #[test]
    fn delivers_a_screen_sized_and_a_full_texture() {
        let folder = tempfile::tempdir().unwrap();

        let (textures, decoded_size) = decode_in_full(wide_jpeg_in(folder.path(), 3200, 200));

        assert_eq!(decoded_size, (3200, 200));
        assert_eq!(textures.screen.size(), (SCREEN_EDGE, 160));
        assert_eq!(textures.full.size(), (3200, 200));
    }

    #[test]
    fn replaces_the_preview_of_a_photo_with_its_full_picture() {
        let (textures, decoded_size) = decode_in_full(Item::Synthetic(0));

        assert_eq!(decoded_size, synthetic::FULL_EDGES);
        assert_eq!(textures.screen.size(), synthetic::FULL_EDGES);
        assert_eq!(textures.full.size(), synthetic::FULL_EDGES);
    }
}
