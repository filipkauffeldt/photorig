use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Condvar, Mutex};
use std::time::Instant;

use photorig_preview::{MovieInfo, RgbaImage, decode_jpeg, orient};
use rune::Pixels;

use super::forgettings::Asked;
use super::previews::IngestPreview;
use super::{Loader, LoaderEvent, Shared, VideoFacts, lock};
use crate::clip_picture::{decode_picture_of_movie, picture_file_of, upright_size_of_picture_file};
use crate::contained_panic::contain_a_panic;
use crate::display_color::DisplayColors;
use crate::error::{AppError, describe};
use crate::facts::read_movie_info;
use crate::library::Item;
use crate::picture_file;

pub(crate) const BASE_THUMBNAIL_EDGE: u32 = 320;
const THUMBNAIL_EDGES: [u32; 3] = [BASE_THUMBNAIL_EDGE, 640, 1280];
const ASSUMED_ASPECT: f32 = 1.5;
const ASPECT_TOLERANCE: f32 = 0.02;

pub(crate) fn thumbnail_edge_covering(device_pixels: f32) -> u32 {
    let [.., largest] = THUMBNAIL_EDGES;
    THUMBNAIL_EDGES
        .into_iter()
        .find(|&edge| edge as f32 >= device_pixels)
        .unwrap_or(largest)
}

struct Job {
    asked: Asked,
    texture: Pixels,
    edge: u32,
    retains_before: u64,
}

#[derive(Clone, Copy)]
enum Lane {
    Ordinary,
    LargePictures,
}

#[derive(Default)]
struct Pending {
    jobs: HashMap<usize, Job>,
    large_jobs: HashMap<usize, Job>,
    // The large picture being decoded, and whether it has been scrolled away from since.
    large_running: Option<(usize, bool)>,
    ranks: HashMap<usize, usize>,
    retains: u64,
    running: usize,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: Mutex<Pending>,
    ready: Condvar,
    large_ready: Condvar,
}

impl Queue {
    fn push(&self, index: usize, mut job: Job) {
        let mut pending = lock(&self.pending);
        job.retains_before = pending.retains;
        pending.jobs.insert(index, job);
        drop(pending);
        self.ready.notify_one();
    }

    fn take_most_urgent(&self, lane: Lane) -> Option<Job> {
        let mut pending = lock(&self.pending);
        loop {
            if pending.closed {
                return None;
            }
            let Pending {
                jobs,
                large_jobs,
                ranks,
                ..
            } = &mut *pending;
            let (jobs, ready) = match lane {
                Lane::Ordinary => (jobs, &self.ready),
                Lane::LargePictures => (large_jobs, &self.large_ready),
            };
            let most_urgent = jobs
                .keys()
                .copied()
                .min_by_key(|index| ranks.get(index).copied().unwrap_or(usize::MAX));
            if let Some(index) = most_urgent
                && let Some(job) = jobs.remove(&index)
            {
                pending.running += 1;
                if let Lane::LargePictures = lane {
                    pending.large_running = Some((index, false));
                }
                return Some(job);
            }
            pending = ready
                .wait(pending)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn hand_over_to_the_large_lane(&self, job: Job) {
        let index = job.asked.index;
        let mut pending = lock(&self.pending);
        let has_a_newer_request =
            pending.jobs.contains_key(&index) || pending.large_jobs.contains_key(&index);
        // A worker had it in hand, so a retain since it was asked for could not remove it.
        let was_dropped =
            pending.retains > job.retains_before && !pending.ranks.contains_key(&index);
        if !has_a_newer_request && !was_dropped {
            pending.large_jobs.insert(index, job);
        }
        drop(pending);
        self.large_ready.notify_one();
    }

    fn still_wants_the_large_one(&self) -> bool {
        let pending = lock(&self.pending);
        !pending.closed && !matches!(pending.large_running, Some((_, true)))
    }

    fn finish_one(&self) {
        lock(&self.pending).running -= 1;
    }

    fn keep_only(&self, most_urgent_first: &[usize]) {
        let mut pending = lock(&self.pending);
        pending.retains += 1;
        pending.ranks = most_urgent_first
            .iter()
            .enumerate()
            .map(|(rank, &index)| (index, rank))
            .collect();
        let Pending {
            jobs,
            large_jobs,
            large_running,
            ranks,
            ..
        } = &mut *pending;
        jobs.retain(|index, _| ranks.contains_key(index));
        large_jobs.retain(|index, _| ranks.contains_key(index));
        if let Some((index, scrolled_away)) = large_running {
            *scrolled_away |= !ranks.contains_key(index);
        }
    }

    pub(super) fn outstanding(&self) -> usize {
        let pending = lock(&self.pending);
        pending.jobs.len() + pending.large_jobs.len() + pending.running
    }

    pub(super) fn close(&self) {
        lock(&self.pending).closed = true;
        self.ready.notify_all();
        self.large_ready.notify_all();
    }
}

pub(super) fn work(shared: &Shared) {
    while let Some(job) = shared.thumbnails.take_most_urgent(Lane::Ordinary) {
        let asked = job.asked;
        containing_a_panic(shared, asked, || {
            let item = shared.item(asked.index);
            match item.is_some_and(|item| picture_file::is_large_picture(&item.path())) {
                true => shared.thumbnails.hand_over_to_the_large_lane(job),
                false => decode_into(shared, &job, &|| true),
            }
        });
        shared.thumbnails.finish_one();
    }
}

pub(super) fn work_on_large_pictures(shared: &Shared) {
    while let Some(job) = shared.thumbnails.take_most_urgent(Lane::LargePictures) {
        containing_a_panic(shared, job.asked, || {
            let is_wanted = || shared.thumbnails.still_wants_the_large_one();
            decode_into(shared, &job, &is_wanted);
        });
        shared.thumbnails.finish_one();
    }
}

fn containing_a_panic(shared: &Shared, asked: Asked, decode: impl FnOnce()) {
    if contain_a_panic(decode).is_err() {
        shared.failed.fetch_add(1, Ordering::Relaxed);
        shared.show_as_unreadable(asked);
    }
}

fn decode_into(shared: &Shared, job: &Job, is_wanted: &dyn Fn() -> bool) {
    let index = job.asked.index;
    let Some(item) = shared.item(index) else {
        return;
    };
    shared.thumbnail_gate.wait_while_held();
    if item.is_video() {
        show_video(shared, job, &item);
        return;
    }
    let started = Instant::now();
    let from_ingest = lock(&shared.previews)
        .get(index)
        .and_then(|preview| decode_ingest_preview(&preview, job.edge));
    let decoded = match from_ingest {
        Some(image) => Ok((image, DisplayColors::of(&item))),
        None => read_thumbnail_following_a_rename(shared, index, &item, job.edge, is_wanted),
    };
    match decoded {
        Ok((image, colors)) => {
            show_thumbnail(shared, &job.texture, image, &colors, started);
            shared.show_as_readable(job.asked);
        }
        // Given up on half way, which says nothing about the file.
        Err(_) if !is_wanted() => {}
        Err(error) => match error.cannot_show() {
            Some(why) => shared.mark_as_not_shown(job.asked, why),
            None => report_an_unreadable_thumbnail(shared, job.asked, &item, &error),
        },
    }
}

fn show_thumbnail(
    shared: &Shared,
    texture: &Pixels,
    image: RgbaImage,
    colors: &DisplayColors,
    started: Instant,
) {
    let microseconds = started.elapsed().as_micros() as u64;
    shared
        .decode_microseconds
        .fetch_add(microseconds, Ordering::Relaxed);
    shared.decoded.fetch_add(1, Ordering::Relaxed);
    let aspect = image.width as f32 / image.height.max(1) as f32;
    colors.show(texture, image);
    if (aspect - ASSUMED_ASPECT).abs() > ASPECT_TOLERANCE {
        shared.publish_thumbnail_shape_changed_once_per_drain();
    }
}

fn report_an_unreadable_thumbnail(shared: &Shared, asked: Asked, item: &Item, error: &AppError) {
    shared.failed.fetch_add(1, Ordering::Relaxed);
    eprintln!("thumbnail {}: {}", item.name(), describe(error));
    shared.show_as_unreadable(asked);
}

fn read_thumbnail_following_a_rename(
    shared: &Shared,
    index: usize,
    item: &Item,
    edge: u32,
    is_wanted: &dyn Fn() -> bool,
) -> Result<(RgbaImage, DisplayColors), AppError> {
    item.thumbnail_with_colors(edge, is_wanted)
        .or_else(|failure| match shared.item(index) {
            Some(renamed) if renamed != *item => renamed.thumbnail_with_colors(edge, is_wanted),
            _ => Err(failure),
        })
}

// A video's tile asks for a thumbnail whether or not the clip holds a picture, which keeps reading
// its length off the UI thread and in the order the cells are needed.
fn show_video(shared: &Shared, job: &Job, video: &Item) {
    let path = video.path();
    let Some(movie) = read_movie_info(&path) else {
        return;
    };
    let picture_size = show_picture_of_movie(shared, job, &path, &movie);
    let facts = VideoFacts {
        length: movie.duration,
        picture_size,
    };
    keep_video_facts(shared, job.asked, video, facts);
}

fn show_picture_of_movie(
    shared: &Shared,
    job: &Job,
    video: &Path,
    movie: &MovieInfo,
) -> Option<(u32, u32)> {
    let picture_size = match movie.pictures.last() {
        Some(largest) => movie.upright_size(largest),
        None => upright_size_of_picture_file(&picture_file_of(video)?)?,
    };
    let started = Instant::now();
    match decode_picture_of_movie(video, movie, job.edge) {
        Ok((image, colors)) => {
            show_thumbnail(shared, &job.texture, image, &colors, started);
            Some(picture_size)
        }
        Err(error) => {
            eprintln!("thumbnail: {}", describe(&error));
            None
        }
    }
}

fn keep_video_facts(shared: &Shared, asked: Asked, video: &Item, facts: VideoFacts) {
    shared.forgettings.unless_forgotten_since(asked, || {
        if shared.item(asked.index).as_ref() == Some(video) {
            lock(&shared.videos).insert(asked.index, facts);
            shared.publish(LoaderEvent::VideoRead);
        }
    });
}

fn decode_ingest_preview(preview: &IngestPreview, edge: u32) -> Option<RgbaImage> {
    let image = decode_jpeg(&preview.jpeg, Some(edge)).ok()?;
    // Camera JPEGs embed only a 160 px stamp, so the file itself is better then.
    let is_big_enough = image.width.max(image.height) >= edge;
    is_big_enough.then(|| orient(image, preview.orientation))
}

pub(crate) struct CacheUsage {
    pub(crate) textures: usize,
    pub(crate) bytes: usize,
}

#[derive(Clone)]
struct Held {
    texture: Pixels,
    edge: u32,
}

#[derive(Default)]
pub(crate) struct ThumbnailCache {
    held: RefCell<HashMap<usize, Held>>,
}

impl ThumbnailCache {
    pub(crate) fn texture_at(&self, index: usize, edge: u32, loader: &Loader) -> Pixels {
        let held = self.held.borrow().get(&index).cloned();
        match held {
            Some(held) if held.edge == edge => held.texture,
            Some(held) => self.decode(index, held.texture, edge, loader),
            None => self.decode(index, Pixels::new(), edge, loader),
        }
    }

    pub(crate) fn any_texture(&self, index: usize, loader: &Loader) -> Pixels {
        match self.peek(index) {
            Some(texture) => texture,
            None => self.decode(index, Pixels::new(), BASE_THUMBNAIL_EDGE, loader),
        }
    }

    pub(crate) fn forget(&self, index: usize) {
        self.held.borrow_mut().remove(&index);
    }

    pub(crate) fn peek(&self, index: usize) -> Option<Pixels> {
        self.held
            .borrow()
            .get(&index)
            .map(|held| held.texture.clone())
    }

    #[cfg(test)]
    pub(crate) fn decoded(&self, index: usize) -> Option<Pixels> {
        self.peek(index).filter(|texture| texture.size().0 > 0)
    }

    pub(crate) fn retain_only(&self, most_urgent_first: &[usize], loader: &Loader) {
        let kept: HashSet<usize> = most_urgent_first.iter().copied().collect();
        self.held
            .borrow_mut()
            .retain(|index, _| kept.contains(index));
        loader.shared.thumbnails.keep_only(most_urgent_first);
    }

    pub(crate) fn usage(&self) -> CacheUsage {
        let held = self.held.borrow();
        let bytes = held
            .values()
            .map(|held| {
                let (width, height) = held.texture.size();
                width as usize * height as usize * 4
            })
            .sum();
        CacheUsage {
            textures: held.len(),
            bytes,
        }
    }

    fn decode(&self, index: usize, texture: Pixels, edge: u32, loader: &Loader) -> Pixels {
        let held = Held {
            texture: texture.clone(),
            edge,
        };
        self.held.borrow_mut().insert(index, held);
        let job = Job {
            asked: loader.shared.forgettings.asked_now(index),
            texture: texture.clone(),
            edge,
            retains_before: 0,
        };
        if loader.decode_inline {
            decode_into(&loader.shared, &job, &|| true);
        } else {
            loader.shared.thumbnails.push(index, job);
        }
        texture
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photorig_core::Orientation;

    use super::*;
    use crate::display_color::tests::{adobe_rgb_photo_in, assert_shows_adobe_rgb_in_srgb};
    use crate::facts::tests::jpeg_taken_with;
    use crate::loader::LoaderEvent;
    use crate::loader::MOST_THUMBNAIL_WORKERS;
    use crate::loader::forgettings::Forgettings;
    use crate::loader::tests::{synthetic_items, wait_until};
    use crate::picture_file::tests::{
        PSD_CMYK, PSD_RGB, hold_the_large_picture_turn, psd_without_pixels,
    };

    #[test]
    fn workers_fill_a_requested_thumbnail() {
        let loader = Loader::new(synthetic_items(4), false);
        let cache = ThumbnailCache::default();

        let texture = cache.texture_at(2, BASE_THUMBNAIL_EDGE, &loader);

        wait_until("thumbnail", || texture.size() == (320, 213));
        assert_eq!(cache.usage().bytes, 320 * 213 * 4);
    }

    #[test]
    fn a_thumbnail_that_panics_is_unreadable_and_the_next_one_is_decoded() {
        let loader = Loader::new(synthetic_items(2), false);
        let cache = ThumbnailCache::default();
        loader.release_thumbnail_decodes_into_a_panic();

        cache.any_texture(0, &loader);
        wait_until("the failed thumbnail", || {
            loader.thumbnails_outstanding() == 0
        });
        let next = cache.any_texture(1, &loader);

        wait_until("the next thumbnail", || next.size() == (320, 213));
        assert!(loader.is_unreadable(0) && !loader.is_unreadable(1));
        assert!(
            (loader.take_events().iter())
                .any(|event| matches!(event, LoaderEvent::UnreadableChanged))
        );
    }

    #[test]
    fn a_larger_size_is_decoded_into_the_same_texture() {
        let loader = Loader::new(synthetic_items(4), true);
        let cache = ThumbnailCache::default();
        let small = cache.texture_at(2, BASE_THUMBNAIL_EDGE, &loader);

        cache.texture_at(2, 640, &loader);

        assert_eq!(small.size(), (640, 426));
        assert_eq!(cache.usage().textures, 1);
    }

    #[test]
    fn drops_textures_that_are_not_retained() {
        let loader = Loader::new(synthetic_items(100), true);
        let cache = ThumbnailCache::default();
        for index in 0..100 {
            cache.any_texture(index, &loader);
        }

        cache.retain_only(&[50, 7, 99], &loader);

        assert_eq!(cache.usage().textures, 3);
        assert!(cache.peek(7).is_some() && cache.peek(8).is_none());
    }

    #[test]
    fn a_photo_from_ingest_is_drawn_from_its_preview_bytes_without_its_file() {
        let loader = Loader::new(Vec::new().into(), true);
        loader.append(Item::File {
            path: "no/such/photo.NEF".into(),
            companion: None,
            voice_memo: None,
        });
        let preview = Item::Synthetic(0).thumbnail(640).unwrap();
        let jpeg = photorig_preview::encode_jpeg(&preview, 80).unwrap();
        loader.offer_preview(0, jpeg, Orientation::Rotate90);
        let cache = ThumbnailCache::default();

        let texture = cache.texture_at(0, BASE_THUMBNAIL_EDGE, &loader);

        assert_eq!(texture.size(), (213, 320));
    }

    fn portrait_photos_in(folder: &Path, count: usize) -> Arc<[Item]> {
        (0..count)
            .map(|number| {
                let path = folder.join(format!("portrait{number}.jpg"));
                std::fs::write(
                    &path,
                    jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 6),
                )
                .unwrap();
                Item::File {
                    path,
                    companion: None,
                    voice_memo: None,
                }
            })
            .collect()
    }

    fn shape_events(loader: &Loader) -> usize {
        (loader.take_events().iter())
            .filter(|event| matches!(event, LoaderEvent::PictureShapeChanged))
            .count()
    }

    #[test]
    fn thumbnails_finishing_before_the_events_are_taken_announce_a_new_shape_once() {
        let folder = tempfile::tempdir().unwrap();
        let loader = Loader::new(portrait_photos_in(folder.path(), 5), true);
        let cache = ThumbnailCache::default();
        loader.take_events();

        for index in 0..5 {
            cache.texture_at(index, BASE_THUMBNAIL_EDGE, &loader);
        }

        assert_eq!(shape_events(&loader), 1);
    }

    #[test]
    fn a_thumbnail_finishing_after_the_events_were_taken_announces_its_shape_again() {
        let folder = tempfile::tempdir().unwrap();
        let loader = Loader::new(portrait_photos_in(folder.path(), 2), true);
        let cache = ThumbnailCache::default();
        cache.texture_at(0, BASE_THUMBNAIL_EDGE, &loader);
        assert_eq!(shape_events(&loader), 1);

        cache.texture_at(1, BASE_THUMBNAIL_EDGE, &loader);

        assert_eq!(shape_events(&loader), 1);
    }

    #[test]
    fn thumbnails_in_the_usual_shape_announce_nothing() {
        let loader = Loader::new(synthetic_items(3), true);
        let cache = ThumbnailCache::default();
        loader.take_events();

        for index in 0..3 {
            cache.texture_at(index, BASE_THUMBNAIL_EDGE, &loader);
        }

        assert_eq!(shape_events(&loader), 0);
    }

    #[test]
    fn picks_the_smallest_edge_that_covers_the_cell() {
        assert_eq!(thumbnail_edge_covering(150.0), 320);
        assert_eq!(thumbnail_edge_covering(321.0), 640);
        assert_eq!(thumbnail_edge_covering(840.0), 1280);
        assert_eq!(thumbnail_edge_covering(4000.0), 1280);
    }

    #[test]
    fn a_thumbnail_of_an_adobe_rgb_photo_holds_srgb_values() {
        let folder = tempfile::tempdir().unwrap();
        let loader = Loader::new(vec![adobe_rgb_photo_in(folder.path())].into(), true);

        let texture = ThumbnailCache::default().texture_at(0, BASE_THUMBNAIL_EDGE, &loader);

        assert_shows_adobe_rgb_in_srgb(&texture);
    }

    #[test]
    fn a_thumbnail_from_ingest_preview_bytes_is_converted_like_the_photo_it_came_from() {
        let folder = tempfile::tempdir().unwrap();
        let photo = adobe_rgb_photo_in(folder.path());
        let preview_bytes = std::fs::read(photo.path()).unwrap();
        let loader = Loader::new(vec![photo].into(), true);
        loader.offer_preview(0, preview_bytes, Orientation::Normal);

        let texture = ThumbnailCache::default().texture_at(0, 64, &loader);

        assert_shows_adobe_rgb_in_srgb(&texture);
    }

    #[test]
    fn a_thumbnail_asked_for_before_its_photo_was_forgotten_cannot_leave_it_unreadable() {
        let missing_photo = Item::File {
            path: "no/such/photo.jpg".into(),
            companion: None,
            voice_memo: None,
        };
        let loader = Loader::new(vec![missing_photo].into(), false);
        loader.hold_thumbnail_decodes();
        ThumbnailCache::default().any_texture(0, &loader);

        loader.forget(0);
        loader.release_thumbnail_decodes();

        wait_until("the thumbnail", || loader.thumbnails_outstanding() == 0);
        assert!(!loader.is_unreadable(0));
    }

    #[test]
    fn large_pictures_waiting_their_turn_hold_back_no_other_thumbnail_and_are_dropped_when_left() {
        let folder = tempfile::tempdir().unwrap();
        let mut items: Vec<Item> = (0..MOST_THUMBNAIL_WORKERS + 1)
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
        items.extend(portrait_photos_in(folder.path(), 1).iter().cloned());
        let loader = Loader::new(items.into(), false);
        let cache = ThumbnailCache::default();
        let turn = hold_the_large_picture_turn();
        for index in 0..large {
            cache.any_texture(index, &loader);
        }

        let jpeg = cache.any_texture(large, &loader);
        wait_until("the JPEG's thumbnail", || jpeg.size() != (0, 0));
        cache.retain_only(&[large], &loader);
        drop(turn);

        wait_until("the large pictures to be dropped", || {
            loader.thumbnails_outstanding() == 0
        });
        assert!((0..large).all(|index| !loader.is_unreadable(index)));
    }

    #[test]
    fn a_large_picture_forgotten_while_it_was_decoded_says_nothing_about_its_replacement() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("print.psd");
        std::fs::write(&path, psd_without_pixels(5000, 5000, PSD_CMYK)).unwrap();
        let photo = Item::File {
            path,
            companion: None,
            voice_memo: None,
        };
        let loader = Loader::new(vec![photo].into(), false);
        let turn = hold_the_large_picture_turn();
        ThumbnailCache::default().any_texture(0, &loader);
        wait_until("the large picture's thread to take it", || {
            lock(&loader.shared.thumbnails.pending)
                .large_running
                .is_some()
        });

        loader.forget(0);
        drop(turn);

        wait_until("the thumbnail", || loader.thumbnails_outstanding() == 0);
        assert!(!loader.is_unreadable(0));
        assert_eq!(loader.cannot_show(0), None);
    }

    #[test]
    fn a_late_hand_over_to_the_large_lane_leaves_a_newer_request_in_place() {
        let queue = Queue::default();
        let job = |edge| Job {
            asked: Forgettings::default().asked_now(0),
            texture: Pixels::new(),
            edge,
            retains_before: 0,
        };
        queue.push(0, job(640));

        queue.hand_over_to_the_large_lane(job(320));

        assert!(lock(&queue.pending).large_jobs.is_empty());
    }

    #[test]
    fn a_large_job_dropped_while_a_worker_read_its_header_is_not_handed_over() {
        let queue = Queue::default();
        let job = Job {
            asked: Forgettings::default().asked_now(0),
            texture: Pixels::new(),
            edge: BASE_THUMBNAIL_EDGE,
            retains_before: 0,
        };
        queue.push(0, job);
        let in_hand = queue.take_most_urgent(Lane::Ordinary).unwrap();
        queue.keep_only(&[1]);

        queue.hand_over_to_the_large_lane(in_hand);

        assert!(lock(&queue.pending).large_jobs.is_empty());
    }
}
