use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use photorig_preview::RgbaImage;
use rune::Pixels;

use super::forgettings::{Asked, Forgettings};
use super::peaking::{MarksJob, MarksPriority, MarksWanted, PeakingMarks};
use super::{LoaderEvent, Shared, lock};
use crate::contained_panic::contain_a_panic;
use crate::decode;
use crate::detail_region::{PixelBounds, Region, cropped, cropped_to_shape, pixel_bounds};
use crate::display_color::DisplayColors;
use crate::error::AppError;
use crate::library::Item;
use crate::picture_file;

pub(crate) const SCREEN_EDGE: u32 = 2560;

const MOST_CACHED_FULL_PICTURES: usize = 4;

#[derive(Clone, Default)]
pub(crate) struct LoupeTextures {
    pub(crate) screen: Pixels,
    pub(crate) full: Pixels,
    screen_awaits_the_render: Arc<AtomicBool>,
    pub(crate) screen_marks: PeakingMarks,
    pub(crate) detail_marks: PeakingMarks,
}

impl LoupeTextures {
    pub(crate) fn holds_the_screen_picture(&self) -> bool {
        self.screen.size().0 > 0 && !self.screen_awaits_the_render.load(Ordering::SeqCst)
    }

    fn show_screen(&self, colors: &DisplayColors, picture: RgbaImage) {
        colors.show(&self.screen, picture);
        self.screen_awaits_the_render.store(false, Ordering::SeqCst);
    }

    pub(super) fn release_marks(&self) {
        self.screen_marks.release();
        self.detail_marks.release();
    }

    fn show_screen_until_the_render(&self, colors: &DisplayColors, preview: RgbaImage) {
        self.screen_awaits_the_render.store(true, Ordering::SeqCst);
        colors.show(&self.screen, preview);
    }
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
    pub(crate) marks: Option<MarksPriority>,
}

#[derive(Clone)]
struct DecodedFull {
    item: Item,
    picture: Arc<RgbaImage>,
    colors: DisplayColors,
}

#[derive(Default)]
struct Pending {
    in_priority_order: Vec<(Asked, LoupeRequest)>,
    large_in_priority_order: Vec<(Asked, LoupeRequest)>,
    latest_wanted: HashMap<usize, LoupeResolution>,
    decoded_full: HashMap<usize, DecodedFull>,
    marks: MarksWanted,
    being_decoded: Vec<usize>,
    closed: bool,
}

impl Pending {
    fn want(&mut self, requests: &[LoupeRequest]) -> Vec<DecodedFull> {
        self.latest_wanted = requests
            .iter()
            .map(|request| (request.index, request.resolution))
            .collect();
        self.marks.replace(requests);
        let (kept, evicted): (HashMap<_, _>, HashMap<_, _>) =
            std::mem::take(&mut self.decoded_full)
                .into_iter()
                .partition(|(index, _)| self.wants_detail_of(*index));
        self.decoded_full = kept;
        evicted.into_values().collect()
    }

    fn next_marks_job(&self) -> Option<MarksJob> {
        let waiting = (self.in_priority_order.iter())
            .chain(&self.large_in_priority_order)
            .map(|(asked, _)| asked.index);
        self.marks
            .next_job(self.being_decoded.iter().copied().chain(waiting))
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
    pub(super) fn replace(&self, requests: &[LoupeRequest], forgettings: &Forgettings) {
        let asked_now: Vec<(Asked, LoupeRequest)> = requests
            .iter()
            .map(|request| (forgettings.asked_now(request.index), request.clone()))
            .collect();
        let mut pending = lock(&self.pending);
        let not_started: HashSet<usize> = (pending.in_priority_order.iter())
            .chain(&pending.large_in_priority_order)
            .map(|(asked, _)| asked.index)
            .collect();
        pending.large_in_priority_order.clear();
        pending.in_priority_order = asked_now
            .into_iter()
            .filter(|(_, request)| request.is_new || not_started.contains(&request.index))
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

    #[cfg(test)]
    pub(super) fn not_started_count(&self) -> usize {
        let pending = lock(&self.pending);
        pending.in_priority_order.len() + pending.large_in_priority_order.len()
    }

    #[cfg(test)]
    pub(super) fn hold_compare_and_zoom_decodes(&self) -> std::sync::MutexGuard<'_, ()> {
        lock(&self.compare_decoding)
    }

    fn take_first(&self, lane: Lane) -> Option<(Asked, LoupeRequest)> {
        let mut pending = lock(&self.pending);
        loop {
            if pending.closed {
                return None;
            }
            let waiting = match lane {
                Lane::Ordinary => &mut pending.in_priority_order,
                Lane::LargePictures => &mut pending.large_in_priority_order,
            };
            if !waiting.is_empty() {
                let (asked, request) = waiting.remove(0);
                pending.being_decoded.push(request.index);
                return Some((asked, request));
            }
            pending = self
                .ready
                .wait(pending)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    // Not where a newer set of requests has since taken its place.
    fn hand_over_to_the_large_lane(&self, asked: Asked, request: LoupeRequest) {
        let mut pending = lock(&self.pending);
        let is_still_the_latest =
            pending.latest_wanted.get(&request.index) == Some(&request.resolution);
        let is_waiting_again = (pending.in_priority_order.iter())
            .chain(&pending.large_in_priority_order)
            .any(|(waiting, _)| waiting.index == request.index);
        if is_still_the_latest && !is_waiting_again {
            pending.large_in_priority_order.push((asked, request));
        }
    }

    fn finish_decoding(&self, index: usize) {
        let mut pending = lock(&self.pending);
        let decoding = pending.being_decoded.iter().position(|&held| held == index);
        if let Some(position) = decoding {
            pending.being_decoded.swap_remove(position);
        }
        drop(pending);
        self.ready.notify_all();
    }

    pub(super) fn wait_for_marks_job(&self) -> Option<MarksJob> {
        let mut pending = lock(&self.pending);
        loop {
            if pending.closed {
                return None;
            }
            if let Some(job) = pending.next_marks_job() {
                return Some(job);
            }
            pending = self
                .ready
                .wait(pending)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    pub(super) fn next_marks_job(&self) -> Option<MarksJob> {
        lock(&self.pending).next_marks_job()
    }

    pub(super) fn while_still_wanted(&self, job: &MarksJob, keep: impl FnOnce()) -> bool {
        let pending = lock(&self.pending);
        let is_still_wanted = !pending.closed && pending.marks.includes(job);
        if is_still_wanted {
            keep();
        }
        is_still_wanted
    }

    fn a_newer_request_replaced(&self, request: &LoupeRequest) -> bool {
        lock(&self.pending)
            .latest_wanted
            .get(&request.index)
            .is_some_and(|latest| *latest != request.resolution)
    }

    fn still_wants(&self, index: usize) -> bool {
        let pending = lock(&self.pending);
        !pending.closed && pending.latest_wanted.contains_key(&index)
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

#[derive(Clone, Copy, PartialEq)]
enum Lane {
    Ordinary,
    LargePictures,
}

pub(super) fn work(shared: &Shared) {
    while let Some((asked, request)) = shared.loupe.take_first(Lane::Ordinary) {
        let index = request.index;
        containing_a_panic(shared, asked, || {
            let item = shared.item(index);
            match item.is_some_and(|item| picture_file::is_large_picture(&item.path())) {
                true => shared.loupe.hand_over_to_the_large_lane(asked, request),
                false => decode_into(shared, asked, &request),
            }
        });
        shared.loupe.finish_decoding(index);
    }
}

pub(super) fn work_on_large_pictures(shared: &Shared) {
    while let Some((asked, request)) = shared.loupe.take_first(Lane::LargePictures) {
        containing_a_panic(shared, asked, || {
            decode_in_lane(shared, asked, &request, Lane::LargePictures);
        });
        shared.loupe.finish_decoding(request.index);
    }
}

fn containing_a_panic(shared: &Shared, asked: Asked, decode: impl FnOnce()) {
    if let Err(stopped) = contain_a_panic(decode) {
        shared.report_a_stopped_decode(asked, stopped);
    }
}

pub(super) fn decode_into(shared: &Shared, asked: Asked, request: &LoupeRequest) {
    decode_in_lane(shared, asked, request, Lane::Ordinary);
}

// A large picture takes its turn elsewhere, and must not make another photo's zoom wait for it.
fn compare_turn(shared: &Shared, lane: Lane) -> Option<MutexGuard<'_, ()>> {
    (lane == Lane::Ordinary).then(|| lock(&shared.loupe.compare_decoding))
}

fn decode_in_lane(shared: &Shared, asked: Asked, request: &LoupeRequest, lane: Lane) {
    let index = request.index;
    let Some(item) = (shared.item(index)).filter(|item| !item.is_heif()) else {
        return;
    };
    match request.resolution {
        LoupeResolution::Screen => {
            let _one_compare_decode_at_a_time = compare_turn(shared, lane);
            let outcome = show_screen_size(shared, request, &item).map(|()| Shown::Preview);
            publish_outcome(shared, asked, &item, outcome);
        }
        LoupeResolution::Stage => {
            let outcome = show_stage_size(shared, request, &item).map(|()| Shown::Preview);
            publish_outcome(shared, asked, &item, outcome);
        }
        LoupeResolution::Detail(region) => {
            let _one_compare_decode_at_a_time = compare_turn(shared, lane);
            if shared.loupe.a_newer_request_replaced(request) {
                return;
            }
            let outcome = show_detail(shared, asked, &item, &request.textures, &region);
            publish_outcome(shared, asked, &item, outcome);
        }
    }
}

fn publish_outcome(shared: &Shared, asked: Asked, item: &Item, outcome: Result<Shown, AppError>) {
    let index = asked.index;
    match outcome {
        Ok(Shown::Detail { full_size, bounds }) => shared.publish_unless_forgotten(
            asked,
            LoaderEvent::DetailDecoded {
                index,
                full_size,
                bounds,
            },
        ),
        Ok(Shown::Preview) => shared.publish(LoaderEvent::PictureShapeChanged),
        // Given up on half way, which says nothing about the file.
        Err(_) if item.is_picture() && !shared.loupe.still_wants(index) => {}
        // A clip with no picture, or a damaged one, keeps its tile.
        Err(_) if item.is_video() => {}
        Err(error) => shared.report_a_failed_decode(asked, &error),
    }
}

pub(super) fn screen_picture(
    item: &Item,
    is_wanted: &dyn Fn() -> bool,
) -> Result<RgbaImage, AppError> {
    match item.preview()? {
        Some(preview) => Ok(preview),
        None => screen_size_picture(item, is_wanted),
    }
}

fn screen_size_picture(item: &Item, is_wanted: &dyn Fn() -> bool) -> Result<RgbaImage, AppError> {
    item.thumbnail_while(SCREEN_EDGE, is_wanted)
}

fn show_stage_size(shared: &Shared, request: &LoupeRequest, item: &Item) -> Result<(), AppError> {
    let colors = DisplayColors::of(item);
    let is_wanted = || shared.loupe.still_wants(request.index);
    let stage = match item.preview()? {
        Some(preview) if covers_the_screen(&preview) => preview,
        Some(preview) => {
            let render_shape = item.render_shape(SCREEN_EDGE);
            show_ahead_of_the_render(shared, &request.textures, &colors, preview, render_shape);
            shared.loupe_render_gate.wait_while_held();
            if !shared.loupe.still_wants(request.index) {
                return Ok(());
            }
            // A render that falls back to the small preview must keep the shape on screen.
            cropped_to_shape(screen_size_picture(item, &is_wanted)?, render_shape)
        }
        None => screen_size_picture(item, &is_wanted)?,
    };
    request.textures.show_screen(&colors, stage);
    Ok(())
}

fn show_ahead_of_the_render(
    shared: &Shared,
    textures: &LoupeTextures,
    colors: &DisplayColors,
    preview: RgbaImage,
    render_shape: Option<(u32, u32)>,
) {
    let (shown_width, shown_height) = textures.screen.size();
    let holds_a_larger_picture = shown_width.max(shown_height) > preview.width.max(preview.height);
    if holds_a_larger_picture {
        return;
    }
    let preview = cropped_to_shape(preview, render_shape);
    textures.show_screen_until_the_render(colors, preview);
    shared.publish(LoaderEvent::PictureShapeChanged);
}

fn covers_the_screen(picture: &RgbaImage) -> bool {
    picture.width.max(picture.height) >= SCREEN_EDGE
}

fn show_screen_size(shared: &Shared, request: &LoupeRequest, item: &Item) -> Result<(), AppError> {
    let screen = screen_picture(item, &|| shared.loupe.still_wants(request.index))?;
    request
        .textures
        .show_screen(&DisplayColors::of(item), screen);
    Ok(())
}

fn show_detail(
    shared: &Shared,
    asked: Asked,
    item: &Item,
    textures: &LoupeTextures,
    region: &Region,
) -> Result<Shown, AppError> {
    let decoded = decoded_full_picture(shared, asked, item)?;
    if !textures.holds_the_screen_picture() {
        let screen = decode::scaled_copy(&decoded.picture, SCREEN_EDGE)?;
        textures.show_screen(&decoded.colors, screen);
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
    asked: Asked,
    item: &Item,
) -> Result<DecodedFull, AppError> {
    if let Some(decoded) = shared.loupe.decoded_full_of(asked.index, item) {
        return Ok(decoded);
    }
    let decoded = DecodedFull {
        item: item.clone(),
        picture: Arc::new(item.full_while(&|| shared.loupe.still_wants(asked.index))?),
        colors: DisplayColors::of(item),
    };
    keep_while_zoomed_in(shared, asked, &decoded);
    Ok(decoded)
}

fn keep_while_zoomed_in(shared: &Shared, asked: Asked, decoded: &DecodedFull) {
    let index = asked.index;
    shared.forgettings.unless_forgotten_since(asked, || {
        let mut pending = lock(&shared.loupe.pending);
        let has_room = pending.decoded_full.len() < MOST_CACHED_FULL_PICTURES;
        let still_the_photo_at_index = shared.item(index).as_ref() == Some(&decoded.item);
        if pending.wants_detail_of(index) && has_room && still_the_photo_at_index {
            pending.decoded_full.insert(index, decoded.clone());
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::display_color::tests::{adobe_rgb_photo_in, assert_shows_adobe_rgb_in_srgb};
    use crate::loader::LOUPE_WORKERS;
    use crate::loader::Loader;
    use crate::loader::tests::{synthetic_items, wait_until};
    use crate::picture_file::tests::{
        PSD_RGB, grey_tiff_of, hold_the_large_picture_turn, psd_without_pixels,
    };
    use crate::shooting_info::tests::raw_with_recorded_size_and_previews;
    use crate::synthetic;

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
            marks: None,
        };
        (request, textures)
    }

    fn want_marked(index: usize, priority: MarksPriority) -> (LoupeRequest, LoupeTextures) {
        let (mut request, textures) = want(index, LoupeResolution::Stage);
        request.marks = Some(priority);
        (request, textures)
    }

    fn give_a_screen_picture(textures: &LoupeTextures) {
        textures.screen.set(1, 1, vec![0; 4]);
    }

    #[test]
    fn marks_wait_for_every_picture_on_screen_but_not_for_a_prefetched_one() {
        let queue = Queue::default();
        let (shown, shown_textures) = want_marked(0, MarksPriority::UnderCursor);
        let (prefetched, _) = want_marked(1, MarksPriority::Prefetched);
        queue.replace(&[shown.clone(), prefetched], &Forgettings::default());
        assert!(queue.next_marks_job().is_none());
        queue.take_first(Lane::Ordinary).unwrap();
        give_a_screen_picture(&shown_textures);
        assert!(queue.next_marks_job().is_none());

        queue.finish_decoding(0);

        assert!(queue.next_marks_job().unwrap().is_for(&shown));
    }

    #[test]
    fn marks_of_a_photo_that_was_left_are_not_kept() {
        let queue = Queue::default();
        let (left, textures) = want_marked(0, MarksPriority::UnderCursor);
        queue.replace(std::slice::from_ref(&left), &Forgettings::default());
        queue.take_first(Lane::Ordinary).unwrap();
        give_a_screen_picture(&textures);
        queue.finish_decoding(0);
        let job = queue.next_marks_job().unwrap();

        let next = want_marked(1, MarksPriority::UnderCursor).0;
        queue.replace(&[next], &Forgettings::default());

        assert!(!queue.while_still_wanted(&job, || panic!("kept")));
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
            marks: None,
        }]);
        let mut events = Vec::new();
        wait_until("the loupe decode", || {
            events.extend(loader.take_events());
            textures.holds_the_screen_picture() && events.iter().any(finishes_a_loupe_decode)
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
    fn a_loupe_decode_that_panics_is_reported_and_the_next_one_is_delivered() {
        let loader = Loader::new(synthetic_items(2), false);
        let (failing, _) = want(0, LoupeResolution::Stage);
        let (next, textures) = want(1, LoupeResolution::Stage);
        loader.shared.loupe_render_gate.release_into_a_panic();

        loader.want_loupe(&[failing]);
        let mut events = Vec::new();
        wait_until("the failed decode", || {
            events.extend(loader.take_events());
            (events.iter()).any(|event| matches!(event, LoaderEvent::Failed { index: 0, .. }))
        });
        loader.want_loupe(&[next]);

        wait_until("the next decode", || textures.holds_the_screen_picture());
        assert!(loader.is_unreadable(0) && !loader.is_unreadable(1));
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
            marks: None,
        };
        let forgettings = &loader.shared.forgettings;
        loader.shared.loupe.replace(&[detail_of(0.5)], forgettings);

        decode_into(&loader.shared, forgettings.asked_now(0), &detail_of(0.0));

        assert_eq!(textures.full.size(), (0, 0));
        assert!(!loader.take_events().iter().any(finishes_a_loupe_decode));
    }

    #[test]
    fn at_fit_decodes_a_photo_whose_preview_is_smaller_than_the_screen() {
        let (textures, _) = decode(Item::Synthetic(0), LoupeResolution::Stage);

        assert_eq!(textures.screen.size(), (SCREEN_EDGE, SCREEN_EDGE * 2 / 3));
        assert_eq!(textures.full.size(), (0, 0));
    }

    const LETTERBOXED_PREVIEW: (u32, u32) = (1616, 1212);
    const PICTURE_INSIDE_THE_BARS: (u32, u32) = (1616, 1077);
    const RENDERED_AT_SCREEN_SIZE: (u32, u32) = (SCREEN_EDGE, 1707);

    fn jpeg_with_bars(width: u32, height: u32, picture_height: u32) -> Vec<u8> {
        let bar = (height - picture_height) / 2;
        let pixels = (0..height)
            .flat_map(|row| {
                let grey = match (bar..bar + picture_height).contains(&row) {
                    true => LIGHT_GREY,
                    false => 0,
                };
                [grey, grey, grey, 255].repeat(width as usize)
            })
            .collect();
        let picture = RgbaImage {
            width,
            height,
            pixels,
        };
        photorig_preview::encode_jpeg(&picture, 90).unwrap()
    }

    fn raw_with_a_letterboxed_preview_in(folder: &Path) -> Item {
        let (width, height) = LETTERBOXED_PREVIEW;
        let preview = jpeg_with_bars(width, height, PICTURE_INSIDE_THE_BARS.1);
        let full = jpeg_with_bars(3000, 2000, 2000);
        let path = folder.join("letterboxed.ARW");
        let raw = raw_with_recorded_size_and_previews(1, (3000, 2000), &[&preview, &full]);
        std::fs::write(&path, raw).unwrap();
        Item::File {
            path,
            companion: None,
            voice_memo: None,
        }
    }

    fn show_the_preview_and_hold_the_render(photo: Item) -> (Loader, LoupeTextures) {
        let loader = Loader::new(vec![photo].into(), false);
        loader.hold_loupe_renders();
        let (request, textures) = want(0, LoupeResolution::Stage);
        loader.want_loupe(&[request]);
        wait_until("the small preview", || textures.screen.size() != (0, 0));
        (loader, textures)
    }

    fn finished_loupe_decodes(events: &[LoaderEvent]) -> usize {
        (events.iter())
            .filter(|event| finishes_a_loupe_decode(event))
            .count()
    }

    fn release_the_render_and_wait_for_the_outcome(loader: &Loader) -> Vec<LoaderEvent> {
        let mut events = loader.take_events();
        let before = finished_loupe_decodes(&events);
        loader.release_loupe_renders();
        wait_until("the render to be over", || {
            events.extend(loader.take_events());
            finished_loupe_decodes(&events) > before
        });
        events
    }

    #[test]
    fn the_small_preview_is_on_screen_while_the_render_is_still_to_come() {
        let (loader, textures) = show_the_preview_and_hold_the_render(Item::Synthetic(0));

        assert_eq!(textures.screen.size(), synthetic::PREVIEW_EDGES);
        release_the_render_and_wait_for_the_outcome(&loader);
        assert_eq!(textures.screen.size().0, SCREEN_EDGE);
    }

    #[test]
    fn a_photo_no_longer_wanted_after_its_preview_is_not_rendered() {
        let (loader, textures) = show_the_preview_and_hold_the_render(Item::Synthetic(0));

        loader.want_loupe(&[]);
        release_the_render_and_wait_for_the_outcome(&loader);

        assert_eq!(textures.screen.size(), synthetic::PREVIEW_EDGES);
    }

    #[test]
    fn the_preview_takes_the_shape_of_the_render_that_replaces_it() {
        let folder = tempfile::tempdir().unwrap();
        let (loader, textures) =
            show_the_preview_and_hold_the_render(raw_with_a_letterboxed_preview_in(folder.path()));

        assert_eq!(textures.screen.size(), PICTURE_INSIDE_THE_BARS);
        let top_left = textures.screen.with_rgba(|_, _, rgba| rgba[0]).unwrap();
        assert!(
            top_left.abs_diff(LIGHT_GREY) <= 8,
            "a bar is left: {top_left}"
        );
        release_the_render_and_wait_for_the_outcome(&loader);
        assert_eq!(textures.screen.size(), RENDERED_AT_SCREEN_SIZE);
    }

    #[test]
    fn a_render_that_fails_leaves_the_preview_on_screen_and_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        let photo = raw_with_a_letterboxed_preview_in(folder.path());
        let (loader, textures) = show_the_preview_and_hold_the_render(photo.clone());
        let preview = textures.screen.size();

        std::fs::remove_file(photo.path()).unwrap();
        let events = release_the_render_and_wait_for_the_outcome(&loader);

        assert_eq!(textures.screen.size(), preview);
        assert!((events.iter()).any(|event| matches!(event, LoaderEvent::Failed { index: 0, .. })));
    }

    fn stage_request_again(textures: &LoupeTextures) -> LoupeRequest {
        LoupeRequest {
            textures: textures.clone(),
            ..want(0, LoupeResolution::Stage).0
        }
    }

    #[test]
    fn a_preview_left_by_compare_is_reshaped_and_not_taken_for_the_render() {
        let folder = tempfile::tempdir().unwrap();
        let loader = Loader::new(
            vec![raw_with_a_letterboxed_preview_in(folder.path())].into(),
            false,
        );
        let (compare_request, textures) = want(0, LoupeResolution::Screen);
        loader.want_loupe(&[compare_request]);
        wait_until("the compare picture", || {
            textures.holds_the_screen_picture()
        });
        assert_eq!(textures.screen.size(), LETTERBOXED_PREVIEW);
        loader.hold_loupe_renders();

        loader.want_loupe(&[stage_request_again(&textures)]);

        wait_until("the reshaped preview", || {
            textures.screen.size() == PICTURE_INSIDE_THE_BARS
        });
        assert!(!textures.holds_the_screen_picture());
        loader.release_loupe_renders();
        wait_until("the render", || textures.holds_the_screen_picture());
        assert_eq!(textures.screen.size(), RENDERED_AT_SCREEN_SIZE);
    }

    #[test]
    fn a_picture_already_rendered_is_not_taken_back_to_its_preview() {
        let loader = Loader::new(vec![Item::Synthetic(0)].into(), true);
        let (request, textures) = want(0, LoupeResolution::Stage);
        loader.want_loupe(&[request]);
        loader.take_events();

        loader.want_loupe(&[stage_request_again(&textures)]);

        assert_eq!(finished_loupe_decodes(&loader.take_events()), 1);
        assert_eq!(textures.screen.size().0, SCREEN_EDGE);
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
        let asked = loader.shared.forgettings.asked_now(0);
        show_detail(&loader.shared, asked, &photo, &textures, &half_at(0.0)).unwrap();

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

    #[test]
    fn a_zoom_asked_for_before_the_photo_was_forgotten_keeps_no_picture_for_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let tiff = Item::File {
            path: folder.path().join("wide.tif"),
            companion: None,
            voice_memo: None,
        };
        std::fs::write(tiff.path(), grey_tiff_of(3200, 200, DARK_GREY)).unwrap();
        let jpeg = wide_jpeg_in(folder.path(), 3200, 200);
        for photo in [jpeg, tiff] {
            let loader = Loader::new(vec![photo.clone()].into(), false);
            let zoomed_decodes = loader.hold_compare_and_zoom_decodes();
            let asked_before = zoom_into(&loader, 0, half_at(0.0));
            wait_until("a worker to take the detail", || {
                loader.loupe_requests_not_started() == 0
            });

            loader.forget(0);
            drop(zoomed_decodes);
            wait_until("the crop asked for before", || {
                asked_before.full.size().0 > 0
            });
            match photo.is_picture() {
                true => std::fs::write(photo.path(), grey_tiff_of(3200, 200, LIGHT_GREY)).unwrap(),
                false => repaint(&photo, LIGHT_GREY),
            }
            let asked_after = zoom_into(&loader, 0, half_at(0.0));

            wait_until("the crop asked for after", || asked_after.full.size().0 > 0);
            assert!(first_grey(&asked_after).abs_diff(LIGHT_GREY) <= 3);
        }
    }

    #[test]
    fn large_pictures_waiting_their_turn_leave_the_loupe_to_the_other_photos() {
        let folder = tempfile::tempdir().unwrap();
        let mut items: Vec<Item> = (0..=LOUPE_WORKERS)
            .map(|number| {
                let path = folder.path().join(format!("large{number}.psd"));
                std::fs::write(&path, psd_without_pixels(5000, 5000, PSD_RGB)).unwrap();
                Item::File {
                    path,
                    companion: None,
                    voice_memo: None,
                }
            })
            .collect();
        let large = items.len();
        items.push(wide_jpeg_in(folder.path(), 320, 200));
        let loader = Loader::new(items.into(), false);
        let turn = hold_the_large_picture_turn();

        let (requests, textures): (Vec<_>, Vec<_>) = (0..=large)
            .map(|index| want(index, LoupeResolution::Stage))
            .unzip();
        loader.want_loupe(&requests);

        wait_until("the JPEG's screen picture", || {
            textures[large].screen.size() != (0, 0)
        });
        drop(turn);
    }
}
