use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use chrono::NaiveDateTime;
use rune::Pixels;

use super::thumbnails::BASE_THUMBNAIL_EDGE;
use crate::clip_picture::picture_file_of;
use crate::contained_panic::contain_a_panic;
use crate::error::{AppError, describe};
use crate::facts::{read_capture_facts, read_movie_info};
use crate::library::{self, Item};
use crate::settings::Sorting;
use crate::state::compare_in_sort_order;

const TILES_PER_COVER: usize = 4;
const COVER_WORKERS: usize = 2;

pub(crate) type CoverTiles = [Pixels; TILES_PER_COVER];
pub(crate) type KnownCaptureTimes = Arc<HashMap<OsString, Option<NaiveDateTime>>>;

type Serve = Arc<dyn Fn(&CoverJob) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CoverRequest {
    pub(crate) folder: PathBuf,
    pub(crate) photo_count: usize,
    pub(crate) sorting: Sorting,
}

struct CoverJob {
    request: CoverRequest,
    known_capture_times: KnownCaptureTimes,
    tiles: CoverTiles,
    cancelled: Arc<AtomicBool>,
}

impl CoverJob {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

struct HeldCover {
    tiles: CoverTiles,
    cancelled: Arc<AtomicBool>,
}

impl HeldCover {
    fn new() -> Self {
        Self {
            tiles: CoverTiles::default(),
            cancelled: Arc::default(),
        }
    }

    fn job_for(&self, request: &CoverRequest, known_capture_times: KnownCaptureTimes) -> CoverJob {
        CoverJob {
            request: request.clone(),
            known_capture_times,
            tiles: self.tiles.clone(),
            cancelled: self.cancelled.clone(),
        }
    }
}

impl Drop for HeldCover {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Waiting {
    jobs: VecDeque<CoverJob>,
    closed: bool,
}

#[derive(Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    arrived: Condvar,
}

impl Queue {
    fn push(&self, job: CoverJob) {
        let mut waiting = self.lock();
        waiting.jobs.retain(|queued| !queued.is_cancelled());
        waiting.jobs.push_back(job);
        drop(waiting);
        self.arrived.notify_one();
    }

    fn take_next(&self) -> Option<CoverJob> {
        let mut waiting = self.lock();
        loop {
            if waiting.closed {
                return None;
            }
            if let Some(job) = waiting.jobs.pop_front() {
                return Some(job);
            }
            waiting = self
                .arrived
                .wait(waiting)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn close(&self) {
        self.lock().closed = true;
        self.arrived.notify_all();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct CoverPool {
    queue: Arc<Queue>,
}

impl CoverPool {
    fn start(serve: &Serve) -> Option<Self> {
        let queue = Arc::new(Queue::default());
        let started = (0..COVER_WORKERS)
            .filter(|_| spawn_worker(&queue, serve))
            .count();
        let pool = Self { queue };
        (started > 0).then_some(pool)
    }
}

impl Drop for CoverPool {
    fn drop(&mut self) {
        self.queue.close();
    }
}

fn spawn_worker(queue: &Arc<Queue>, serve: &Serve) -> bool {
    let (queue, serve) = (queue.clone(), serve.clone());
    let spawned = std::thread::Builder::new()
        .name("folder-cover".into())
        .spawn(move || serve_until_closed(&queue, serve.as_ref()));
    match spawned {
        Ok(_) => true,
        Err(source) => {
            eprintln!("{}", describe(&AppError::SpawnWorkerThread { source }));
            false
        }
    }
}

fn serve_until_closed(queue: &Queue, serve: &(dyn Fn(&CoverJob) + Send + Sync)) {
    while let Some(job) = queue.take_next() {
        if !job.is_cancelled() {
            // Its tiles stay empty, as for a folder that cannot be listed.
            let _ = contain_a_panic(|| serve(&job));
        }
    }
}

pub(crate) struct FolderCovers {
    held: HashMap<CoverRequest, HeldCover>,
    pool: Option<CoverPool>,
    serve: Serve,
}

impl Default for FolderCovers {
    fn default() -> Self {
        Self::serving_with(decode_into_the_tiles)
    }
}

impl FolderCovers {
    fn serving_with(serve: impl Fn(&CoverJob) + Send + Sync + 'static) -> Self {
        Self {
            held: HashMap::new(),
            pool: None,
            serve: Arc::new(serve),
        }
    }

    pub(crate) fn tiles_for(
        &mut self,
        requests: &[CoverRequest],
        decode_inline: bool,
        known_capture_times_of: impl Fn(&Path) -> KnownCaptureTimes,
    ) -> Vec<CoverTiles> {
        let mut still_wanted: HashMap<CoverRequest, HeldCover> = HashMap::new();
        for request in requests {
            if still_wanted.contains_key(request) {
                continue;
            }
            let held = match self.held.remove(request) {
                Some(held) => held,
                None => self.start_decoding(request, decode_inline, &known_capture_times_of),
            };
            still_wanted.insert(request.clone(), held);
        }
        let tiles_in_request_order = (requests.iter())
            .map(|request| still_wanted[request].tiles.clone())
            .collect();
        self.held = still_wanted;
        tiles_in_request_order
    }

    fn start_decoding(
        &mut self,
        request: &CoverRequest,
        decode_inline: bool,
        known_capture_times_of: &impl Fn(&Path) -> KnownCaptureTimes,
    ) -> HeldCover {
        let held = HeldCover::new();
        let known_capture_times = match request.sorting.order.needs_capture_times() {
            true => known_capture_times_of(&request.folder),
            false => KnownCaptureTimes::default(),
        };
        let job = held.job_for(request, known_capture_times);
        match decode_inline {
            true => (self.serve)(&job),
            false => self.queue_for_the_workers(job),
        }
        held
    }

    fn queue_for_the_workers(&mut self, job: CoverJob) {
        if self.pool.is_none() {
            self.pool = CoverPool::start(&self.serve);
        }
        if let Some(pool) = &self.pool {
            pool.queue.push(job);
        }
    }
}

fn decode_into_the_tiles(job: &CoverJob) {
    let photos = first_photos_in_sort_order(
        &job.request.folder,
        job.request.sorting,
        &job.known_capture_times,
        || job.is_cancelled(),
    );
    match photos {
        Ok(photos) => photos
            .iter()
            .zip(&job.tiles)
            .take_while(|_| !job.is_cancelled())
            .for_each(|(photo, tile)| decode_tile(photo, tile, &|| !job.is_cancelled())),
        Err(error) => eprintln!("folder cover: {}", describe(&error)),
    }
}

fn first_photos_in_sort_order(
    folder: &Path,
    sorting: Sorting,
    known_capture_times: &KnownCaptureTimes,
    is_cancelled: impl Fn() -> bool,
) -> Result<Vec<Item>, AppError> {
    let mut photos = Vec::new();
    let listed = library::items_in_folder(folder)?.items;
    for photo in listed.into_iter().filter(|item| !item.is_heif()) {
        if is_cancelled() {
            return Ok(Vec::new());
        }
        let path = photo.path();
        let capture_time = match sorting.order.needs_capture_times() {
            true => capture_time_of(&path, known_capture_times),
            false => None,
        };
        photos.push((path, capture_time, photo));
    }
    photos.sort_by(
        |(first_path, first_time, _), (second_path, second_time, _)| {
            compare_in_sort_order(
                (first_path, *first_time),
                (second_path, *second_time),
                sorting,
            )
        },
    );
    Ok(photos
        .into_iter()
        .map(|(_, _, photo)| photo)
        .take_while(|_| !is_cancelled())
        .filter(has_a_picture_for_a_tile)
        .take(TILES_PER_COVER)
        .collect())
}

fn has_a_picture_for_a_tile(photo: &Item) -> bool {
    !photo.is_video()
        || read_movie_info(&photo.path()).is_some_and(|movie| !movie.pictures.is_empty())
        || picture_file_of(&photo.path()).is_some()
}

fn capture_time_of(path: &Path, known_capture_times: &KnownCaptureTimes) -> Option<NaiveDateTime> {
    let already_read = path
        .file_name()
        .and_then(|name| known_capture_times.get(name));
    match already_read {
        Some(capture_time) => *capture_time,
        None => read_capture_facts(path).capture_time,
    }
}

fn decode_tile(photo: &Item, tile: &Pixels, is_wanted: &dyn Fn() -> bool) {
    match photo.thumbnail_with_colors(BASE_THUMBNAIL_EDGE, is_wanted) {
        Ok((image, colors)) => colors.show(tile, image),
        Err(error) => eprintln!("thumbnail {}: {}", photo.name(), describe(&error)),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::clip_picture::tests::{grey_jpeg, movie_with_picture};
    use crate::display_color::tests::{adobe_rgb_photo_in, assert_shows_adobe_rgb_in_srgb};
    use crate::facts::tests::jpeg_taken_with;
    use crate::settings::SortOrder;
    use crate::work_gate::WorkGate;

    const PATIENCE: Duration = Duration::from_secs(30);

    fn folder_of(photos: &[(&str, u32)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (name, second) in photos {
            let taken = format!("2026:12:01 10:00:{second:02}");
            let jpeg = jpeg_taken_with("NIKON Z 6", &taken, 1);
            std::fs::write(folder.path().join(name), jpeg).unwrap();
        }
        folder
    }

    fn nothing_known(_: &Path) -> KnownCaptureTimes {
        KnownCaptureTimes::default()
    }

    #[test]
    fn a_cover_is_made_of_the_files_that_have_a_picture() {
        let folder = folder_of(&[("b.jpg", 1)]);
        std::fs::write(folder.path().join("a.MOV"), b"").unwrap();
        let clip = movie_with_picture(1, &grey_jpeg(160, 90));
        std::fs::write(folder.path().join("c.MOV"), clip).unwrap();

        let items = first_photos_in_sort_order(
            folder.path(),
            forward(SortOrder::Filename),
            &nothing_known(folder.path()),
            || false,
        )
        .unwrap();

        let names: Vec<String> = items.iter().map(Item::name).collect();
        assert_eq!(names, ["b.jpg", "c.MOV"]);
    }

    fn forward(sort: SortOrder) -> Sorting {
        Sorting {
            order: sort,
            reversed: false,
        }
    }

    fn cover_names(folder: &Path, sorting: Sorting) -> Vec<String> {
        cover_names_knowing(folder, sorting, &nothing_known(folder))
    }

    fn cover_names_knowing(
        folder: &Path,
        sorting: Sorting,
        known_capture_times: &KnownCaptureTimes,
    ) -> Vec<String> {
        let photos = first_photos_in_sort_order(folder, sorting, known_capture_times, || false);
        photos.unwrap().iter().map(Item::name).collect()
    }

    fn request_for(folder: &Path) -> CoverRequest {
        CoverRequest {
            folder: folder.to_owned(),
            photo_count: 1,
            sorting: forward(SortOrder::CaptureTime),
        }
    }

    #[test]
    fn covers_a_folder_with_its_first_four_photos_in_the_sort_order() {
        let folder = folder_of(&[
            ("a.jpg", 5),
            ("b.jpg", 4),
            ("c.jpg", 3),
            ("d.jpg", 2),
            ("e.jpg", 1),
        ]);

        assert_eq!(
            cover_names(folder.path(), forward(SortOrder::CaptureTime)),
            ["e.jpg", "d.jpg", "c.jpg", "b.jpg"]
        );
        assert_eq!(
            cover_names(folder.path(), forward(SortOrder::Filename)),
            ["a.jpg", "b.jpg", "c.jpg", "d.jpg"]
        );
        assert_eq!(
            cover_names(
                folder.path(),
                Sorting {
                    order: SortOrder::CaptureTime,
                    reversed: true,
                },
            ),
            ["a.jpg", "b.jpg", "c.jpg", "d.jpg"]
        );
        let mut reversed_request = request_for(folder.path());
        reversed_request.sorting.reversed = true;
        assert_ne!(request_for(folder.path()), reversed_request);
    }

    #[test]
    fn capture_times_already_read_decide_the_order_without_reading_the_files() {
        let folder = folder_of(&[("a.jpg", 1), ("b.jpg", 2), ("c.jpg", 3)]);
        let taken = |second| {
            NaiveDateTime::parse_from_str(
                &format!("2026-12-01 10:00:{second:02}"),
                "%Y-%m-%d %H:%M:%S",
            )
            .ok()
        };
        let known: KnownCaptureTimes = Arc::new(HashMap::from([
            ("a.jpg".into(), taken(30)),
            ("b.jpg".into(), taken(20)),
            ("c.jpg".into(), taken(10)),
        ]));

        let names = cover_names_knowing(folder.path(), forward(SortOrder::CaptureTime), &known);

        assert_eq!(names, ["c.jpg", "b.jpg", "a.jpg"]);
    }

    #[test]
    fn a_photo_whose_capture_time_is_not_known_is_read_from_its_file() {
        let folder = folder_of(&[("a.jpg", 1), ("b.jpg", 2), ("c.jpg", 3)]);
        let known: KnownCaptureTimes = Arc::new(HashMap::from([("a.jpg".into(), None)]));

        let names = cover_names_knowing(folder.path(), forward(SortOrder::CaptureTime), &known);

        assert_eq!(names, ["b.jpg", "c.jpg", "a.jpg"]);
    }

    #[test]
    fn a_cancelled_cover_lists_no_photos() {
        let folder = folder_of(&[("a.jpg", 1)]);

        let photos = first_photos_in_sort_order(
            folder.path(),
            forward(SortOrder::CaptureTime),
            &KnownCaptureTimes::default(),
            || true,
        );

        assert!(photos.unwrap().is_empty());
    }

    #[test]
    fn leaves_the_tiles_without_a_photo_empty() {
        let folder = folder_of(&[("a.jpg", 1)]);

        let tiles =
            FolderCovers::default().tiles_for(&[request_for(folder.path())], true, nothing_known);

        let sizes = tiles[0].each_ref().map(Pixels::size);
        assert_eq!(sizes, [(48, 32), (0, 0), (0, 0), (0, 0)]);
    }

    #[test]
    fn requests_for_the_same_folder_share_one_cover() {
        let folder = folder_of(&[("a.jpg", 1)]);
        let request = request_for(folder.path());
        let mut covers = FolderCovers::default();
        covers.tiles_for(&[request.clone(), request.clone()], true, nothing_known);

        let [first, second] = covers
            .tiles_for(&[request.clone(), request], true, nothing_known)
            .try_into()
            .unwrap_or_else(|_| panic!("two covers"));
        first[1].set(1, 1, vec![0; 4]);

        assert_eq!(second[1].size(), (1, 1));
    }

    #[test]
    fn a_cover_tile_of_an_adobe_rgb_photo_holds_srgb_values() {
        let folder = tempfile::tempdir().unwrap();
        adobe_rgb_photo_in(folder.path());

        let tiles =
            FolderCovers::default().tiles_for(&[request_for(folder.path())], true, nothing_known);

        assert_shows_adobe_rgb_in_srgb(&tiles[0][0]);
    }

    #[test]
    fn asks_for_known_capture_times_only_of_new_covers_sorted_by_them() {
        let by_time = folder_of(&[("a.jpg", 1)]);
        let by_name = folder_of(&[("a.jpg", 1)]);
        let asked = AtomicUsize::new(0);
        let counting = |_: &Path| {
            asked.fetch_add(1, Ordering::Relaxed);
            KnownCaptureTimes::default()
        };
        let requests = [
            request_for(by_time.path()),
            CoverRequest {
                sorting: forward(SortOrder::Filename),
                ..request_for(by_name.path())
            },
        ];
        let mut covers = FolderCovers::default();

        covers.tiles_for(&requests, true, counting);
        covers.tiles_for(&requests, true, counting);

        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }

    struct SlowDecoding {
        started: mpsc::Receiver<PathBuf>,
        gate: WorkGate,
        running_at_most: Arc<AtomicUsize>,
    }

    fn covers_decoding_behind_a_closed_gate() -> (FolderCovers, SlowDecoding) {
        let (started_sender, started) = mpsc::channel();
        let started_sender = Mutex::new(started_sender);
        let gate = WorkGate::default();
        gate.hold();
        let held_up = gate.clone();
        let running = Arc::new(AtomicUsize::new(0));
        let running_at_most = Arc::new(AtomicUsize::new(0));
        let (counted, highest) = (running.clone(), running_at_most.clone());
        let covers = FolderCovers::serving_with(move |job| {
            highest.fetch_max(counted.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            let sender = started_sender.lock().unwrap();
            sender.send(job.request.folder.clone()).ok();
            drop(sender);
            held_up.wait_while_held();
            counted.fetch_sub(1, Ordering::SeqCst);
        });
        let slow = SlowDecoding {
            started,
            gate,
            running_at_most,
        };
        (covers, slow)
    }

    fn requests_for_folders(names: &[&str]) -> Vec<CoverRequest> {
        (names.iter())
            .map(|name| request_for(Path::new(name)))
            .collect()
    }

    #[test]
    fn decodes_on_a_bounded_number_of_threads_and_serves_every_cover_in_the_end() {
        let (mut covers, slow) = covers_decoding_behind_a_closed_gate();
        let requests = requests_for_folders(&["/a", "/b", "/c", "/d", "/e"]);

        covers.tiles_for(&requests, false, nothing_known);

        for _ in 0..COVER_WORKERS {
            slow.started.recv_timeout(PATIENCE).unwrap();
        }
        assert!(
            slow.started
                .recv_timeout(Duration::from_millis(100))
                .is_err()
        );
        slow.gate.release();
        for _ in COVER_WORKERS..requests.len() {
            slow.started.recv_timeout(PATIENCE).unwrap();
        }
        assert_eq!(slow.running_at_most.load(Ordering::SeqCst), COVER_WORKERS);
    }

    #[test]
    fn a_cover_that_panics_leaves_its_workers_serving_the_next_ones() {
        let (served, results) = mpsc::channel();
        let served = Mutex::new(served);
        let mut covers = FolderCovers::serving_with(move |job| {
            let folder = job.request.folder.clone();
            assert!(!folder.starts_with("/bad"), "covering fails");
            served.lock().unwrap().send(folder).unwrap();
        });
        let requests = requests_for_folders(&["/bad/a", "/bad/b", "/good"]);

        covers.tiles_for(&requests, false, nothing_known);

        assert_eq!(
            results.recv_timeout(PATIENCE).unwrap(),
            PathBuf::from("/good")
        );
    }

    #[test]
    fn a_cover_no_longer_wanted_is_never_decoded_if_it_has_not_started() {
        let (mut covers, slow) = covers_decoding_behind_a_closed_gate();
        covers.tiles_for(
            &requests_for_folders(&["/a", "/b", "/c"]),
            false,
            nothing_known,
        );
        for _ in 0..COVER_WORKERS {
            slow.started.recv_timeout(PATIENCE).unwrap();
        }

        covers.tiles_for(
            &requests_for_folders(&["/a", "/b", "/d"]),
            false,
            nothing_known,
        );
        slow.gate.release();

        let started_afterwards = slow.started.recv_timeout(PATIENCE).unwrap();
        assert_eq!(started_afterwards, PathBuf::from("/d"));
        assert!(
            slow.started
                .recv_timeout(Duration::from_millis(100))
                .is_err()
        );
    }

    #[test]
    fn dropping_the_covers_cancels_the_waiting_ones_and_ends_the_workers() {
        let marker = Arc::new(());
        let held_by_the_workers = marker.clone();
        let (started_sender, started) = mpsc::channel();
        let started_sender = Mutex::new(started_sender);
        let gate = WorkGate::default();
        gate.hold();
        let held_up = gate.clone();
        let mut covers = FolderCovers::serving_with(move |job| {
            let _held = &held_by_the_workers;
            started_sender
                .lock()
                .unwrap()
                .send(job.request.folder.clone())
                .ok();
            held_up.wait_while_held();
        });
        covers.tiles_for(
            &requests_for_folders(&["/a", "/b", "/c"]),
            false,
            nothing_known,
        );
        for _ in 0..COVER_WORKERS {
            started.recv_timeout(PATIENCE).unwrap();
        }

        drop(covers);
        gate.release();

        let give_up = Instant::now() + PATIENCE;
        while Arc::strong_count(&marker) > 1 && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(Arc::strong_count(&marker), 1);
        assert!(started.try_recv().is_err());
    }
}
