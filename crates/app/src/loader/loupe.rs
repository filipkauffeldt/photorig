use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex};

use photorig_preview::RgbaImage;
use rune::Pixels;

use super::{LoaderEvent, Shared, lock};
use crate::decode;
use crate::detail_region::{PixelBounds, Region, cropped, pixel_bounds};
use crate::display_color::DisplayColors;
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
    Detail(Region),
}

enum Shown {
    Preview,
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
    latest_wanted: HashMap<usize, LoupeResolution>,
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
        pending.in_priority_order = requests
            .iter()
            .filter(|request| request.is_new || not_started.contains(&request.index))
            .cloned()
            .collect();
        pending.latest_wanted = requests
            .iter()
            .map(|request| (request.index, request.resolution))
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

    fn a_newer_request_replaced(&self, request: &LoupeRequest) -> bool {
        lock(&self.pending)
            .latest_wanted
            .get(&request.index)
            .is_some_and(|latest| *latest != request.resolution)
    }

    pub(super) fn close(&self) {
        lock(&self.pending).closed = true;
        self.ready.notify_all();
    }
}

pub(super) fn work(shared: &Shared) {
    while let Some(request) = shared.loupe.take_first() {
        decode_into(shared, &request);
    }
}

pub(super) fn decode_into(shared: &Shared, request: &LoupeRequest) {
    let index = request.index;
    let Some(item) = shared.item(index) else {
        return;
    };
    match request.resolution {
        LoupeResolution::Screen => {
            let _one_compare_decode_at_a_time = lock(&shared.loupe.compare_decoding);
            let outcome = show_screen_size(&item, &request.textures).map(|()| Shown::Preview);
            publish_outcome(shared, index, outcome);
        }
        LoupeResolution::Stage => {
            let outcome = show_stage_size(&item, &request.textures).map(|()| Shown::Preview);
            publish_outcome(shared, index, outcome);
        }
        LoupeResolution::Detail(region) => {
            let _one_compare_decode_at_a_time = lock(&shared.loupe.compare_decoding);
            if shared.loupe.a_newer_request_replaced(request) {
                return;
            }
            let outcome = show_detail(&item, &request.textures, &region);
            publish_outcome(shared, index, outcome);
        }
    }
}

fn publish_outcome(shared: &Shared, index: usize, outcome: Result<Shown, AppError>) {
    match outcome {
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
    item.thumbnail(SCREEN_EDGE)
}

fn show_stage_size(item: &Item, textures: &LoupeTextures) -> Result<(), AppError> {
    let stage = match item.preview()? {
        Some(preview) if covers_the_screen(&preview) => preview,
        _ => screen_size_picture(item)?,
    };
    DisplayColors::of(item).show(&textures.screen, stage);
    Ok(())
}

fn covers_the_screen(picture: &RgbaImage) -> bool {
    picture.width.max(picture.height) >= SCREEN_EDGE
}

fn show_screen_size(item: &Item, textures: &LoupeTextures) -> Result<(), AppError> {
    let screen = screen_picture(item)?;
    DisplayColors::of(item).show(&textures.screen, screen);
    Ok(())
}

fn show_detail(item: &Item, textures: &LoupeTextures, region: &Region) -> Result<Shown, AppError> {
    let full = item.full()?;
    let colors = DisplayColors::of(item);
    if textures.screen.size().0 == 0 {
        colors.show(&textures.screen, decode::scaled_copy(&full, SCREEN_EDGE)?);
    }
    let full_size = (full.width, full.height);
    let bounds = pixel_bounds(region, full_size);
    let detail = cropped(&full, bounds);
    drop(full);
    colors.show(&textures.full, detail);
    Ok(Shown::Detail { full_size, bounds })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::display_color::tests::{adobe_rgb_photo_in, assert_shows_adobe_rgb_in_srgb};
    use crate::loader::Loader;
    use crate::loader::tests::wait_until;

    fn wide_jpeg_in(folder: &Path, width: u32, height: u32) -> Item {
        let grey = RgbaImage {
            width,
            height,
            pixels: [90, 90, 90, 255].repeat((width * height) as usize),
        };
        let path = folder.join("wide.jpg");
        std::fs::write(&path, photorig_preview::encode_jpeg(&grey, 60).unwrap()).unwrap();
        Item::File {
            path,
            companion: None,
            voice_memo: None,
        }
    }

    fn decode(photo: Item, resolution: LoupeResolution) -> (LoupeTextures, Vec<LoaderEvent>) {
        let loader = Loader::new(vec![photo].into(), false);
        let textures = LoupeTextures::default();
        loader.want_loupe(&[LoupeRequest {
            index: 0,
            textures: textures.clone(),
            resolution,
            is_new: true,
        }]);
        let mut events = Vec::new();
        wait_until("the loupe decode", || {
            events.extend(loader.take_events());
            events.iter().any(finishes_a_loupe_decode)
        });
        (textures, events)
    }

    fn finishes_a_loupe_decode(event: &LoaderEvent) -> bool {
        matches!(
            event,
            LoaderEvent::PictureShapeChanged
                | LoaderEvent::DetailDecoded { .. }
                | LoaderEvent::Failed { .. }
        )
    }

    #[test]
    fn at_fit_delivers_only_a_screen_size_picture() {
        let folder = tempfile::tempdir().unwrap();

        let (textures, _) = decode(
            wide_jpeg_in(folder.path(), 3200, 200),
            LoupeResolution::Stage,
        );

        assert_eq!(textures.screen.size(), (SCREEN_EDGE, 160));
        assert_eq!(textures.full.size(), (0, 0));
    }

    #[test]
    fn zoomed_in_delivers_only_the_crop_it_was_asked_for() {
        let folder = tempfile::tempdir().unwrap();
        let left_half = Region {
            left: 0.0,
            top: 0.0,
            right: 0.5,
            bottom: 1.0,
        };

        let (textures, events) = decode(
            wide_jpeg_in(folder.path(), 3200, 200),
            LoupeResolution::Detail(left_half),
        );

        assert_eq!(textures.full.size(), (1600, 200));
        assert!(events.iter().any(|event| matches!(
            event,
            LoaderEvent::DetailDecoded {
                index: 0,
                full_size: (3200, 200),
                ..
            }
        )));
    }

    #[test]
    fn skips_a_detail_that_a_newer_request_replaced_before_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let loader = Loader::new(vec![wide_jpeg_in(folder.path(), 3200, 200)].into(), true);
        let textures = LoupeTextures::default();
        let detail_of = |left: f32| LoupeRequest {
            index: 0,
            textures: textures.clone(),
            resolution: LoupeResolution::Detail(Region {
                left,
                top: 0.0,
                right: left + 0.5,
                bottom: 1.0,
            }),
            is_new: true,
        };
        loader.shared.loupe.replace(&[detail_of(0.5)]);

        decode_into(&loader.shared, &detail_of(0.0));

        assert_eq!(textures.full.size(), (0, 0));
        assert!(!loader.take_events().iter().any(finishes_a_loupe_decode));
    }

    #[test]
    fn at_fit_decodes_a_photo_whose_preview_is_smaller_than_the_screen() {
        let (textures, _) = decode(Item::Synthetic(0), LoupeResolution::Stage);

        assert_eq!(textures.screen.size(), (SCREEN_EDGE, SCREEN_EDGE * 2 / 3));
        assert_eq!(textures.full.size(), (0, 0));
    }

    #[test]
    fn every_loupe_resolution_of_an_adobe_rgb_photo_holds_srgb_values() {
        let folder = tempfile::tempdir().unwrap();
        let whole_picture = Region {
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
        };

        for resolution in [LoupeResolution::Screen, LoupeResolution::Stage] {
            let (textures, _) = decode(adobe_rgb_photo_in(folder.path()), resolution);
            assert_shows_adobe_rgb_in_srgb(&textures.screen);
        }
        let (textures, _) = decode(
            adobe_rgb_photo_in(folder.path()),
            LoupeResolution::Detail(whole_picture),
        );
        assert_shows_adobe_rgb_in_srgb(&textures.screen);
        assert_shows_adobe_rgb_in_srgb(&textures.full);
    }
}
