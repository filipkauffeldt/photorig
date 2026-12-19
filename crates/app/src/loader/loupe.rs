use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};

use photorig_preview::RgbaImage;
use rune::Pixels;

use super::{LoaderEvent, Shared, lock};
use crate::decode;
use crate::detail_region::{PixelBounds, Region, cropped, pixel_bounds};
use crate::display_color::DisplayColors;
use crate::error::{AppError, describe};
use crate::library::Item;

pub(crate) const SCREEN_EDGE: u32 = 2560;

const MOST_CACHED_FULL_PICTURES: usize = 4;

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

#[derive(Clone)]
struct DecodedFull {
    item: Item,
    picture: Arc<RgbaImage>,
    colors: DisplayColors,
}

#[derive(Default)]
struct Pending {
    in_priority_order: Vec<LoupeRequest>,
    latest_wanted: HashMap<usize, LoupeResolution>,
    decoded_full: HashMap<usize, DecodedFull>,
    closed: bool,
}

impl Pending {
    fn want(&mut self, requests: &[LoupeRequest]) -> Vec<DecodedFull> {
        self.latest_wanted = requests
            .iter()
            .map(|request| (request.index, request.resolution))
            .collect();
        let (kept, evicted): (HashMap<_, _>, HashMap<_, _>) =
            std::mem::take(&mut self.decoded_full)
                .into_iter()
                .partition(|(index, _)| self.wants_detail_of(*index));
        self.decoded_full = kept;
        evicted.into_values().collect()
    }

    fn wants_detail_of(&self, index: usize) -> bool {
        matches!(
            self.latest_wanted.get(&index),
            Some(LoupeResolution::Detail(_))
        )
    }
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
        let evicted = pending.want(requests);
        drop(pending);
        drop(evicted);
        self.ready.notify_all();
    }

    pub(super) fn note_wanted(&self, requests: &[LoupeRequest]) {
        let evicted = lock(&self.pending).want(requests);
        drop(evicted);
    }

    pub(super) fn forget_decoded_full(&self, index: usize) {
        let evicted = lock(&self.pending).decoded_full.remove(&index);
        drop(evicted);
    }

    fn decoded_full_of(&self, index: usize, item: &Item) -> Option<DecodedFull> {
        lock(&self.pending)
            .decoded_full
            .get(&index)
            .filter(|decoded| decoded.item == *item)
            .cloned()
    }

    #[cfg(test)]
    pub(super) fn decoded_full_count(&self) -> usize {
        lock(&self.pending).decoded_full.len()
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
        let mut pending = lock(&self.pending);
        pending.closed = true;
        let evicted = std::mem::take(&mut pending.decoded_full);
        drop(pending);
        drop(evicted);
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
            let outcome = show_detail(shared, index, &item, &request.textures, &region);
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

fn show_detail(
    shared: &Shared,
    index: usize,
    item: &Item,
    textures: &LoupeTextures,
    region: &Region,
) -> Result<Shown, AppError> {
    let decoded = decoded_full_picture(shared, index, item)?;
    if textures.screen.size().0 == 0 {
        let screen = decode::scaled_copy(&decoded.picture, SCREEN_EDGE)?;
        decoded.colors.show(&textures.screen, screen);
    }
    let full_size = (decoded.picture.width, decoded.picture.height);
    let bounds = pixel_bounds(region, full_size);
    decoded
        .colors
        .show(&textures.full, cropped(&decoded.picture, bounds));
    Ok(Shown::Detail { full_size, bounds })
}

fn decoded_full_picture(
    shared: &Shared,
    index: usize,
    item: &Item,
) -> Result<DecodedFull, AppError> {
    if let Some(decoded) = shared.loupe.decoded_full_of(index, item) {
        return Ok(decoded);
    }
    let decoded = DecodedFull {
        item: item.clone(),
        picture: Arc::new(item.full()?),
        colors: DisplayColors::of(item),
    };
    keep_while_zoomed_in(shared, index, &decoded);
    Ok(decoded)
}

fn keep_while_zoomed_in(shared: &Shared, index: usize, decoded: &DecodedFull) {
    let mut pending = lock(&shared.loupe.pending);
    let has_room = pending.decoded_full.len() < MOST_CACHED_FULL_PICTURES;
    let still_the_photo_at_index = shared.item(index).as_ref() == Some(&decoded.item);
    if pending.wants_detail_of(index) && has_room && still_the_photo_at_index {
        pending.decoded_full.insert(index, decoded.clone());
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::display_color::tests::{adobe_rgb_photo_in, assert_shows_adobe_rgb_in_srgb};
    use crate::loader::Loader;
    use crate::loader::tests::wait_until;

    const DARK_GREY: u8 = 90;
    const LIGHT_GREY: u8 = 200;

    fn wide_jpeg_in(folder: &Path, width: u32, height: u32) -> Item {
        grey_jpeg_in(folder, "wide.jpg", width, height, DARK_GREY)
    }

    fn grey_jpeg_in(folder: &Path, name: &str, width: u32, height: u32, grey: u8) -> Item {
        let picture = RgbaImage {
            width,
            height,
            pixels: [grey, grey, grey, 255].repeat((width * height) as usize),
        };
        let path = folder.join(name);
        std::fs::write(&path, photorig_preview::encode_jpeg(&picture, 60).unwrap()).unwrap();
        Item::File {
            path,
            companion: None,
            voice_memo: None,
        }
    }

    fn repaint(photo: &Item, grey: u8) {
        let Item::File { path, .. } = photo else {
            panic!("only files can be repainted");
        };
        let name = path.file_name().unwrap().to_str().unwrap();
        grey_jpeg_in(path.parent().unwrap(), name, 3200, 200, grey);
    }

    fn half_at(left: f32) -> Region {
        Region {
            left,
            top: 0.0,
            right: left + 0.5,
            bottom: 1.0,
        }
    }

    fn want(index: usize, resolution: LoupeResolution) -> (LoupeRequest, LoupeTextures) {
        let textures = LoupeTextures::default();
        let request = LoupeRequest {
            index,
            textures: textures.clone(),
            resolution,
            is_new: true,
        };
        (request, textures)
    }

    fn zoom_into(loader: &Loader, index: usize, region: Region) -> LoupeTextures {
        let (request, textures) = want(index, LoupeResolution::Detail(region));
        loader.want_loupe(&[request]);
        textures
    }

    fn first_grey(textures: &LoupeTextures) -> u8 {
        textures
            .full
            .with_rgba(|_, _, rgba| rgba[0])
            .expect("the crop was delivered")
    }

    fn cached_pictures(loader: &Loader) -> usize {
        loader.shared.loupe.decoded_full_count()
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

    #[test]
    fn panning_a_zoomed_photo_crops_from_the_retained_picture() {
        let folder = tempfile::tempdir().unwrap();
        let photo = wide_jpeg_in(folder.path(), 3200, 200);
        let loader = Loader::new(vec![photo.clone()].into(), true);
        zoom_into(&loader, 0, half_at(0.0));
        repaint(&photo, LIGHT_GREY);

        let panned = zoom_into(&loader, 0, half_at(0.5));

        assert_eq!(panned.full.size(), (1600, 200));
        assert!(first_grey(&panned).abs_diff(DARK_GREY) <= 3);
        assert_eq!(cached_pictures(&loader), 1);
    }

    #[test]
    fn zooming_out_releases_the_retained_picture() {
        let folder = tempfile::tempdir().unwrap();
        let photo = wide_jpeg_in(folder.path(), 3200, 200);
        let loader = Loader::new(vec![photo.clone()].into(), true);
        zoom_into(&loader, 0, half_at(0.0));
        repaint(&photo, LIGHT_GREY);

        for resolution in [LoupeResolution::Stage, LoupeResolution::Screen] {
            let (request, _) = want(0, resolution);
            loader.want_loupe(&[request]);
            assert_eq!(cached_pictures(&loader), 0);
        }

        let zoomed_again = zoom_into(&loader, 0, half_at(0.0));
        assert!(first_grey(&zoomed_again).abs_diff(LIGHT_GREY) <= 3);
    }

    #[test]
    fn moving_to_another_photo_releases_the_previous_retained_picture() {
        let folder = tempfile::tempdir().unwrap();
        let first = grey_jpeg_in(folder.path(), "first.jpg", 3200, 200, DARK_GREY);
        let second = grey_jpeg_in(folder.path(), "second.jpg", 3200, 200, DARK_GREY);
        let loader = Loader::new(vec![first.clone(), second].into(), true);
        zoom_into(&loader, 0, half_at(0.0));

        zoom_into(&loader, 1, half_at(0.0));

        assert_eq!(cached_pictures(&loader), 1);
        repaint(&first, LIGHT_GREY);
        let back_on_first = zoom_into(&loader, 0, half_at(0.0));
        assert!(first_grey(&back_on_first).abs_diff(LIGHT_GREY) <= 3);
    }

    #[test]
    fn returning_to_the_grid_releases_every_retained_picture() {
        let folder = tempfile::tempdir().unwrap();
        let loader = Loader::new(vec![wide_jpeg_in(folder.path(), 3200, 200)].into(), true);
        zoom_into(&loader, 0, half_at(0.0));

        loader.want_loupe(&[]);

        assert_eq!(cached_pictures(&loader), 0);
    }

    #[test]
    fn releases_the_retained_picture_when_the_worker_queue_is_told_to_stop_wanting_it() {
        let folder = tempfile::tempdir().unwrap();
        let loader = Loader::new(vec![wide_jpeg_in(folder.path(), 3200, 200)].into(), false);
        let (request, _) = want(0, LoupeResolution::Detail(half_at(0.0)));
        loader.want_loupe(&[request]);
        wait_until("the picture to be retained", || {
            cached_pictures(&loader) == 1
        });

        loader.want_loupe(&[]);

        assert_eq!(cached_pictures(&loader), 0);
    }

    #[test]
    fn retains_up_to_four_zoomed_compare_panes_and_no_more() {
        let folder = tempfile::tempdir().unwrap();
        let photos: Vec<Item> = (0..5)
            .map(|number| {
                grey_jpeg_in(
                    folder.path(),
                    &format!("{number}.jpg"),
                    3200,
                    200,
                    DARK_GREY,
                )
            })
            .collect();
        let loader = Loader::new(photos.clone().into(), true);
        let requests: Vec<LoupeRequest> = (0..5)
            .map(|index| want(index, LoupeResolution::Detail(half_at(0.0))).0)
            .collect();

        loader.want_loupe(&requests);

        assert_eq!(cached_pictures(&loader), 4);
        let mut one_pane_zoomed_out = requests.clone();
        one_pane_zoomed_out[1].resolution = LoupeResolution::Stage;
        for request in &mut one_pane_zoomed_out {
            request.is_new = false;
        }
        loader.want_loupe(&one_pane_zoomed_out);
        assert_eq!(cached_pictures(&loader), 3);
    }

    #[test]
    fn replacing_a_photo_never_serves_the_picture_retained_for_its_predecessor() {
        let folder = tempfile::tempdir().unwrap();
        let before = grey_jpeg_in(folder.path(), "before.jpg", 3200, 200, DARK_GREY);
        let after = grey_jpeg_in(folder.path(), "after.jpg", 3200, 200, LIGHT_GREY);
        let loader = Loader::new(vec![before].into(), true);
        zoom_into(&loader, 0, half_at(0.0));

        loader.replace(0, after);

        assert_eq!(cached_pictures(&loader), 0);
        let after_replacement = zoom_into(&loader, 0, half_at(0.0));
        assert!(first_grey(&after_replacement).abs_diff(LIGHT_GREY) <= 3);
    }

    #[test]
    fn a_photo_swapped_in_without_eviction_still_never_gets_the_old_picture() {
        let folder = tempfile::tempdir().unwrap();
        let before = grey_jpeg_in(folder.path(), "before.jpg", 3200, 200, DARK_GREY);
        let after = grey_jpeg_in(folder.path(), "after.jpg", 3200, 200, LIGHT_GREY);
        let loader = Loader::new(vec![before].into(), true);
        zoom_into(&loader, 0, half_at(0.0));
        loader.shared.change_items(|items| items[0] = after);

        let after_swap = zoom_into(&loader, 0, half_at(0.0));

        assert!(first_grey(&after_swap).abs_diff(LIGHT_GREY) <= 3);
    }

    #[test]
    fn a_picture_decoded_after_the_photo_was_unzoomed_is_not_retained() {
        let folder = tempfile::tempdir().unwrap();
        let photo = wide_jpeg_in(folder.path(), 3200, 200);
        let loader = Loader::new(vec![photo.clone()].into(), true);
        let (stage_request, _) = want(0, LoupeResolution::Stage);
        loader.shared.loupe.note_wanted(&[stage_request]);

        let textures = LoupeTextures::default();
        show_detail(&loader.shared, 0, &photo, &textures, &half_at(0.0)).unwrap();

        assert_eq!(cached_pictures(&loader), 0);
    }

    #[test]
    fn a_retained_adobe_rgb_picture_still_holds_srgb_values_when_panned() {
        let folder = tempfile::tempdir().unwrap();
        let photo = adobe_rgb_photo_in(folder.path());
        let loader = Loader::new(vec![photo.clone()].into(), true);
        let whole_picture = Region {
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
        };
        zoom_into(&loader, 0, whole_picture);
        let Item::File { path, .. } = &photo else {
            unreachable!("the photo is a file");
        };
        std::fs::remove_file(path).unwrap();

        let panned = zoom_into(&loader, 0, whole_picture);

        assert_shows_adobe_rgb_in_srgb(&panned.full);
    }
}
