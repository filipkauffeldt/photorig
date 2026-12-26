use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::JoinHandle;

use photorig_core::path::display_path;
use photorig_core::{MetadataFields, Orientation};
use photorig_meta::{MetadataChange, MetadataPart, PhotoMetadata, is_dng_path, is_tiff_path};
use rune::Waker;

use super::background_read::ReadMetadata;
use super::halves::JoinReader;
use super::in_camera_rating::{
    read_photo_metadata_showing_the_in_camera_rating, write_change_keeping_the_in_camera_rating,
};
use super::unsaved::{SaveFailure, UnsavedChanges};
use crate::contained_panic::contain_a_panic;
use crate::crop_picture::without_a_crop_of_the_raw;
use crate::error::describe;
use crate::facts::read_capture_facts;
use crate::work_gate::WorkGate;

// why: saving a turn into a DNG or TIFF changes the orientation its previews are decoded with
pub(crate) struct TurnedFile {
    pub(crate) path: PathBuf,
    pub(crate) orientation: Orientation,
}

#[derive(Clone)]
pub(crate) struct SaveFence(Arc<Mutex<Option<Receiver<()>>>>);

impl SaveFence {
    pub(crate) fn already_passed() -> Self {
        Self(Arc::new(Mutex::new(None)))
    }

    fn passing_when_reported_on(passed: Receiver<()>) -> Self {
        Self(Arc::new(Mutex::new(Some(passed))))
    }

    pub(crate) fn wait(&self) {
        let mut pending = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(passed) = pending.take() {
            passed.recv().ok();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SaveWave {
    pub(crate) done: usize,
    pub(crate) total: usize,
}

#[derive(Default)]
struct SaveCounts {
    queued: AtomicUsize,
    written: AtomicUsize,
}

impl SaveCounts {
    fn note_queued(&self) {
        self.queued.fetch_add(1, Ordering::Relaxed);
    }

    fn note_written(&self) {
        self.written.fetch_add(1, Ordering::Release);
    }

    fn wave_in_progress(&self) -> Option<SaveWave> {
        let total = self.queued.load(Ordering::Relaxed);
        let done = self.written.load(Ordering::Acquire);
        if done < total {
            return Some(SaveWave { done, total });
        }
        self.queued.store(0, Ordering::Relaxed);
        self.written.store(0, Ordering::Relaxed);
        None
    }
}

pub(crate) trait MetadataStore {
    fn load(&self, photo: &Path) -> photorig_meta::Result<PhotoMetadata>;
    fn background_reader(&self) -> ReadMetadata;
    fn reader_after_queued_saves(&self) -> JoinReader {
        let snapshot = Mutex::new(self.background_reader());
        Arc::new(move |photo| {
            let read = snapshot.lock().unwrap_or_else(PoisonError::into_inner);
            read(photo)
        })
    }
    fn save(&mut self, photo: &Path, change: MetadataChange);
    fn save_to_the_jpeg_of_a_pair(&mut self, jpeg: &Path, _raw: &Path, change: MetadataChange) {
        self.save(jpeg, change);
    }
    fn unsaved(&self) -> UnsavedChanges {
        UnsavedChanges::default()
    }
    fn retry_unsaved(&mut self) {}
    fn discard_unsaved(&mut self, _asked: Vec<(PathBuf, MetadataChange)>) {}
    fn hold(&mut self, _files: Vec<PathBuf>) {}
    fn release(&mut self, _moves: Vec<(PathBuf, PathBuf)>, _deleted: Vec<PathBuf>) {}
    fn take_turned_files(&mut self) -> Vec<TurnedFile> {
        Vec::new()
    }
    fn wake_through(&mut self, _waker: Waker) {}
    fn wait_for_saves(&mut self) {}
    fn fence_saves(&mut self) -> SaveFence {
        SaveFence::already_passed()
    }
    fn save_wave(&mut self) -> Option<SaveWave> {
        None
    }
    fn for_the_next_folder(self: Box<Self>, saves_flushed: SaveFence) -> Box<dyn MetadataStore> {
        Box::new(SidecarStore::reading_after(saves_flushed))
    }
}

#[derive(Default)]
pub(crate) struct MemoryStore {
    fields_of_unsaved_photos: MetadataFields,
    saved: HashMap<PathBuf, PhotoMetadata>,
}

impl MemoryStore {
    pub(crate) fn with_unsaved_photos_holding(fields: MetadataFields) -> Self {
        Self {
            fields_of_unsaved_photos: fields,
            saved: HashMap::new(),
        }
    }

    fn unsaved_photo(&self) -> PhotoMetadata {
        PhotoMetadata {
            fields: self.fields_of_unsaved_photos.clone(),
            ..PhotoMetadata::default()
        }
    }
}

impl MetadataStore for MemoryStore {
    fn load(&self, photo: &Path) -> photorig_meta::Result<PhotoMetadata> {
        let saved = self.saved.get(photo).cloned();
        Ok(saved.unwrap_or_else(|| self.unsaved_photo()))
    }

    fn background_reader(&self) -> ReadMetadata {
        let snapshot = MemoryStore {
            fields_of_unsaved_photos: self.fields_of_unsaved_photos.clone(),
            saved: self.saved.clone(),
        };
        Box::new(move |photo| snapshot.load(photo))
    }

    fn save(&mut self, photo: &Path, change: MetadataChange) {
        let mut metadata = self
            .saved
            .remove(photo)
            .unwrap_or_else(|| self.unsaved_photo());
        change.apply_to(&mut metadata);
        self.saved.insert(photo.to_owned(), metadata);
    }
}

type WriteChange = fn(&Path, &MetadataChange) -> photorig_meta::Result<()>;

#[derive(Clone)]
struct Writing {
    write: WriteChange,
    turned: Sender<TurnedFile>,
}

enum Work {
    Save(SaveTo, Box<MetadataChange>),
    RetryUnsaved,
    DiscardUnsaved(Vec<(PathBuf, MetadataChange)>),
    Hold(Vec<PathBuf>),
    Release {
        moves: Vec<(PathBuf, PathBuf)>,
        deleted: Vec<PathBuf>,
    },
}

struct SaveTo {
    file: PathBuf,
    raw_of_the_jpeg: Option<PathBuf>,
}

enum Job {
    Do(Work),
    Report(Sender<()>),
    WakeThrough(Waker),
}

pub(crate) struct SidecarStore {
    jobs: Option<Arc<Sender<Job>>>,
    unsaved: UnsavedChanges,
    writer: Option<JoinHandle<()>>,
    counts: Arc<SaveCounts>,
    reads_wait_for: SaveFence,
    writing: Writing,
    turned: Receiver<TurnedFile>,
}

impl SidecarStore {
    pub(crate) fn new() -> Self {
        Self::with_write_gate(WorkGate::default())
    }

    fn reading_after(saves_flushed: SaveFence) -> Self {
        let mut store = Self::new();
        store.reads_wait_for = saves_flushed;
        store
    }

    pub(crate) fn with_write_gate(gate: WorkGate) -> Self {
        Self::writing_with(write_change_keeping_the_in_camera_rating, gate)
    }

    fn writing_with(write: WriteChange, gate: WorkGate) -> Self {
        let (job_sender, jobs) = mpsc::channel();
        let unsaved = UnsavedChanges::default();
        let kept_by_writer = unsaved.clone();
        let counts = Arc::new(SaveCounts::default());
        let written = counts.clone();
        let (turned_sender, turned) = mpsc::channel();
        let writing = Writing {
            write,
            turned: turned_sender,
        };
        let used_by_writer = writing.clone();
        let writer = std::thread::Builder::new()
            .name("metadata-writer".into())
            .spawn(move || do_each(jobs, &kept_by_writer, &written, &gate, &used_by_writer));
        if let Err(error) = &writer {
            eprintln!("metadata: {error}; saving on the UI thread");
        }
        Self {
            jobs: writer.is_ok().then(|| Arc::new(job_sender)),
            unsaved,
            writer: writer.ok(),
            counts,
            reads_wait_for: SaveFence::already_passed(),
            writing,
            turned,
        }
    }

    fn queue_a_save(&mut self, to: SaveTo, change: MetadataChange) {
        self.counts.note_queued();
        self.queue(Work::Save(to, Box::new(change)));
    }

    fn queue(&mut self, work: Work) {
        if let Err(Job::Do(work)) = self.send(Job::Do(work)) {
            perform(work, &self.unsaved, &self.counts, &self.writing);
        }
    }

    fn send(&self, job: Job) -> Result<(), Job> {
        let Some(jobs) = &self.jobs else {
            return Err(job);
        };
        jobs.send(job).map_err(|unsent| unsent.0)
    }
}

impl MetadataStore for SidecarStore {
    fn load(&self, photo: &Path) -> photorig_meta::Result<PhotoMetadata> {
        self.reads_wait_for.wait();
        self.unsaved
            .applied_to(photo, read_photo_metadata_showing_the_in_camera_rating)
    }

    fn background_reader(&self) -> ReadMetadata {
        let saves_flushed = self.reads_wait_for.clone();
        let unsaved = self.unsaved.clone();
        Box::new(move |photo| {
            saves_flushed.wait();
            unsaved.applied_to(photo, read_photo_metadata_showing_the_in_camera_rating)
        })
    }

    fn reader_after_queued_saves(&self) -> JoinReader {
        // Weak, so that dropping the store still ends its writer.
        let jobs = self.jobs.as_ref().map(Arc::downgrade);
        let unsaved = self.unsaved.clone();
        Arc::new(move |photo| {
            wait_for_the_saves_queued_so_far(jobs.as_ref());
            unsaved.applied_to(photo, read_photo_metadata_showing_the_in_camera_rating)
        })
    }

    fn save(&mut self, photo: &Path, change: MetadataChange) {
        let to = SaveTo {
            file: photo.to_owned(),
            raw_of_the_jpeg: None,
        };
        self.queue_a_save(to, change);
    }

    fn save_to_the_jpeg_of_a_pair(&mut self, jpeg: &Path, raw: &Path, change: MetadataChange) {
        let to = SaveTo {
            file: jpeg.to_owned(),
            raw_of_the_jpeg: Some(raw.to_owned()),
        };
        self.queue_a_save(to, change);
    }

    fn unsaved(&self) -> UnsavedChanges {
        self.unsaved.clone()
    }

    fn retry_unsaved(&mut self) {
        self.queue(Work::RetryUnsaved);
    }

    fn discard_unsaved(&mut self, asked: Vec<(PathBuf, MetadataChange)>) {
        self.queue(Work::DiscardUnsaved(asked));
    }

    fn hold(&mut self, files: Vec<PathBuf>) {
        self.queue(Work::Hold(files));
    }

    fn release(&mut self, moves: Vec<(PathBuf, PathBuf)>, deleted: Vec<PathBuf>) {
        self.queue(Work::Release { moves, deleted });
    }

    fn take_turned_files(&mut self) -> Vec<TurnedFile> {
        self.turned.try_iter().collect()
    }

    fn wake_through(&mut self, waker: Waker) {
        self.send(Job::WakeThrough(waker)).ok();
    }

    fn wait_for_saves(&mut self) {
        self.fence_saves().wait();
    }

    fn fence_saves(&mut self) -> SaveFence {
        let (passed_sender, passed) = mpsc::channel();
        match self.send(Job::Report(passed_sender)) {
            Ok(()) => SaveFence::passing_when_reported_on(passed),
            Err(_) => SaveFence::already_passed(),
        }
    }

    fn save_wave(&mut self) -> Option<SaveWave> {
        match self.writer.as_ref().is_some_and(JoinHandle::is_finished) {
            true => None,
            false => self.counts.wave_in_progress(),
        }
    }

    fn for_the_next_folder(
        mut self: Box<Self>,
        saves_flushed: SaveFence,
    ) -> Box<dyn MetadataStore> {
        self.reads_wait_for = saves_flushed;
        self
    }
}

impl Drop for SidecarStore {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(writer) = self.writer.take() {
            writer.join().ok();
        }
    }
}

fn wait_for_the_saves_queued_so_far(jobs: Option<&Weak<Sender<Job>>>) {
    let (passed_sender, passed) = mpsc::channel();
    let asked = jobs
        .and_then(Weak::upgrade)
        .is_some_and(|jobs| jobs.send(Job::Report(passed_sender)).is_ok());
    if asked {
        passed.recv().ok();
    }
}

fn do_each(
    jobs: Receiver<Job>,
    unsaved: &UnsavedChanges,
    counts: &SaveCounts,
    gate: &WorkGate,
    writing: &Writing,
) {
    let mut waker: Option<Waker> = None;
    for job in jobs {
        match job {
            Job::Do(work) => {
                gate.wait_while_held();
                perform(work, unsaved, counts, writing);
                if let Some(wake) = &waker {
                    wake();
                }
            }
            Job::Report(done) => {
                done.send(()).ok();
            }
            Job::WakeThrough(new_waker) => waker = Some(new_waker),
        }
    }
}

fn perform(work: Work, unsaved: &UnsavedChanges, counts: &SaveCounts, writing: &Writing) {
    match work {
        Work::Save(to, change) => {
            write_unless_held(to, *change, unsaved, writing);
            counts.note_written();
        }
        Work::RetryUnsaved => {
            for file in unsaved.files() {
                let to = SaveTo {
                    file,
                    raw_of_the_jpeg: None,
                };
                write_unless_held(to, MetadataChange::default(), unsaved, writing);
            }
        }
        Work::DiscardUnsaved(asked) => unsaved.discard(&asked),
        Work::Hold(files) => unsaved.hold(files),
        Work::Release { moves, deleted } => {
            write_what_was_held_back(&moves, &deleted, unsaved, writing)
        }
    }
}

fn write_unless_held(
    to: SaveTo,
    change: MetadataChange,
    unsaved: &UnsavedChanges,
    writing: &Writing,
) {
    if !unsaved.holds_back(&to.file, to.raw_of_the_jpeg.as_deref(), &change) {
        write_after_what_is_unsaved(to, change, unsaved, writing);
    }
}

// Released only once everything is written, so that whoever waits for that reads it.
fn write_what_was_held_back(
    moves: &[(PathBuf, PathBuf)],
    deleted: &[PathBuf],
    unsaved: &UnsavedChanges,
    writing: &Writing,
) {
    unsaved.follow_moves(moves);
    unsaved.forget(deleted);
    let now_at: HashMap<&PathBuf, &PathBuf> = moves.iter().map(|(from, to)| (from, to)).collect();
    let deleted: HashSet<&PathBuf> = deleted.iter().collect();
    let now = |file: PathBuf| now_at.get(&file).map_or(file, |&to| to.clone());
    for held in unsaved.held_changes() {
        if !deleted.contains(&held.file) {
            let to = SaveTo {
                file: now(held.file),
                raw_of_the_jpeg: held.raw_of_the_jpeg.map(now),
            };
            write_after_what_is_unsaved(to, held.change, unsaved, writing);
        }
    }
    unsaved.release();
}

// One write holds both, so a later save can neither drop nor overtake what failed before it.
fn write_after_what_is_unsaved(
    to: SaveTo,
    change: MetadataChange,
    unsaved: &UnsavedChanges,
    writing: &Writing,
) {
    let photo = to.file;
    let change = match &to.raw_of_the_jpeg {
        Some(raw) => without_a_crop_of_the_raw(change, &photo, raw),
        None => change,
    };
    let change = match unsaved.change_of(&photo) {
        Some(failed_before) => failed_before.followed_by(&change),
        None => change,
    };
    let turns_a_dng_or_tiff =
        change.changes(MetadataPart::Orientation) && (is_dng_path(&photo) || is_tiff_path(&photo));
    let written =
        contain_a_panic(|| (writing.write)(&photo, &change).map_err(|source| describe(&source)))
            .unwrap_or_else(|stopped| Err(stopped.to_string()));
    // why: even a failed save can have turned the file, whose sidecar is written after it
    if turns_a_dng_or_tiff {
        report_the_orientation_of(&photo, &writing.turned);
    }
    match written {
        Ok(()) => unsaved.note_saved(&photo),
        Err(failure) => {
            let reason = format!("{}: {failure}", display_path(&photo));
            unsaved.keep(photo, SaveFailure { change, reason });
        }
    }
}

fn report_the_orientation_of(photo: &Path, turned: &Sender<TurnedFile>) {
    let Ok(facts) = contain_a_panic(|| read_capture_facts(photo)) else {
        return;
    };
    let turned_file = TurnedFile {
        path: photo.to_owned(),
        orientation: facts.orientation,
    };
    turned.send(turned_file).ok();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use photorig_core::Rating;
    use photorig_meta::{CropStatement, read_photo_metadata};

    use super::*;
    use crate::crop_picture::tests::framed_pair;
    use crate::facts::tests::FRAMED_IN_THE_MIDDLE;
    use crate::metadata::SaveCheck;

    fn a_rating() -> MetadataChange {
        MetadataChange::of_rating(Rating::new(3).unwrap())
    }

    #[test]
    fn a_crop_held_while_a_pair_moves_stays_off_the_jpeg_the_camera_cut() {
        let folder = tempfile::tempdir().unwrap();
        let [raw, jpeg] = framed_pair(folder.path());
        let moved = [folder.path().join("b.DNG"), folder.path().join("b.jpg")];
        let cropped = PhotoMetadata {
            crop: CropStatement::Cropped(FRAMED_IN_THE_MIDDLE),
            ..PhotoMetadata::default()
        };
        let change = MetadataChange::between(&PhotoMetadata::default(), &cropped);
        let mut store = SidecarStore::new();
        store.hold(vec![raw.clone(), jpeg.clone()]);
        store.save_to_the_jpeg_of_a_pair(&jpeg, &raw, change.and_rating(Rating::new(3).unwrap()));
        store.wait_for_saves();
        std::fs::rename(&raw, &moved[0]).unwrap();
        std::fs::rename(&jpeg, &moved[1]).unwrap();

        store.release(
            vec![(raw, moved[0].clone()), (jpeg, moved[1].clone())],
            Vec::new(),
        );
        store.wait_for_saves();

        let written = read_photo_metadata(&moved[1]).unwrap();
        assert_eq!(written.rating, Rating::new(3).unwrap());
        assert_eq!(written.crop, CropStatement::Unstated);
    }

    fn save_photos(store: &mut SidecarStore, folder: &Path, names: &[&str]) {
        for name in names {
            let photo = folder.join(name);
            std::fs::write(&photo, b"raw bytes").unwrap();
            store.save(&photo, a_rating());
        }
    }

    fn store_behind_a_closed_gate() -> (SidecarStore, WorkGate) {
        let gate = WorkGate::default();
        gate.hold();
        (SidecarStore::with_write_gate(gate.clone()), gate)
    }

    #[test]
    fn a_store_with_nothing_queued_has_no_save_wave() {
        let mut store = SidecarStore::new();

        assert_eq!(store.save_wave(), None);
    }

    #[test]
    fn saves_waiting_on_the_writer_make_one_wave_counting_what_is_written() {
        let folder = tempfile::tempdir().unwrap();
        let (mut store, gate) = store_behind_a_closed_gate();

        save_photos(&mut store, folder.path(), &["a.NEF", "b.NEF", "c.NEF"]);

        assert_eq!(store.save_wave(), Some(SaveWave { done: 0, total: 3 }));
        gate.release();
        store.wait_for_saves();
        assert_eq!(store.save_wave(), None);
        assert!(folder.path().join("c.xmp").exists());
    }

    #[test]
    fn saves_queued_while_a_wave_runs_join_it() {
        let folder = tempfile::tempdir().unwrap();
        let (mut store, gate) = store_behind_a_closed_gate();
        save_photos(&mut store, folder.path(), &["a.NEF"]);

        save_photos(&mut store, folder.path(), &["b.NEF", "c.NEF"]);

        assert_eq!(store.save_wave(), Some(SaveWave { done: 0, total: 3 }));
        gate.release();
        store.wait_for_saves();
    }

    #[test]
    fn the_next_wave_after_a_drained_one_counts_from_zero() {
        let folder = tempfile::tempdir().unwrap();
        let (mut store, gate) = store_behind_a_closed_gate();
        save_photos(&mut store, folder.path(), &["a.NEF", "b.NEF"]);
        gate.release();
        store.wait_for_saves();
        assert_eq!(store.save_wave(), None);
        gate.hold();

        save_photos(&mut store, folder.path(), &["c.NEF"]);

        assert_eq!(store.save_wave(), Some(SaveWave { done: 0, total: 1 }));
        gate.release();
        store.wait_for_saves();
    }

    #[test]
    fn a_failed_write_still_counts_as_finished() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = SidecarStore::new();
        store.save(&folder.path().join("missing-folder/a.NEF"), a_rating());

        store.wait_for_saves();

        assert_eq!(store.save_wave(), None);
        assert_eq!(store.unsaved().files().len(), 1);
    }

    #[test]
    fn a_write_that_panics_fails_only_its_photo_and_the_hold_is_still_released() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = SidecarStore::writing_with(
            |photo, change| {
                assert!(!photo.ends_with("a.NEF"), "writing fails");
                write_change_keeping_the_in_camera_rating(photo, change)
            },
            WorkGate::default(),
        );
        let failing = folder.path().join("a.NEF");
        store.hold(vec![failing.clone()]);
        save_photos(&mut store, folder.path(), &["a.NEF"]);
        store.release(Vec::new(), Vec::new());

        save_photos(&mut store, folder.path(), &["b.NEF"]);
        store.wait_for_saves();

        assert!(folder.path().join("b.xmp").exists());
        assert_eq!(store.save_wave(), None);
        let reason = store.unsaved().reason_of(&failing).unwrap();
        assert!(
            reason.ends_with("the work stopped unexpectedly"),
            "{reason}"
        );
        assert!(!store.unsaved().holds_changes());
    }

    #[test]
    fn a_fence_passes_only_after_the_saves_before_it_are_written() {
        let folder = tempfile::tempdir().unwrap();
        let (mut store, gate) = store_behind_a_closed_gate();
        save_photos(&mut store, folder.path(), &["a.NEF"]);
        let fence = store.fence_saves();
        assert!(!folder.path().join("a.xmp").exists());

        gate.release();
        fence.wait();

        assert!(folder.path().join("a.xmp").exists());
    }

    #[test]
    fn reads_for_the_next_folder_wait_for_the_saves_flushed_before_the_switch() {
        let folder = tempfile::tempdir().unwrap();
        let (mut store, gate) = store_behind_a_closed_gate();
        save_photos(&mut store, folder.path(), &["a.NEF"]);
        let saves_flushed = store.fence_saves();
        let next_folders_store = Box::new(store).for_the_next_folder(saves_flushed);
        let read = next_folders_store.background_reader();
        let photo = folder.path().join("a.NEF");
        let sidecar = folder.path().join("a.xmp");
        let (finished, reads) = mpsc::channel();
        std::thread::spawn(move || {
            read(&photo).ok();
            finished.send(sidecar.exists()).ok();
        });

        assert!(reads.recv_timeout(Duration::from_millis(100)).is_err());
        gate.release();

        assert!(reads.recv_timeout(Duration::from_secs(30)).unwrap());
    }

    #[test]
    fn a_send_waits_for_the_saves_that_are_held_back() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = SidecarStore::new();
        let photo = folder.path().join("a.NEF");
        store.hold(vec![photo.clone()]);
        save_photos(&mut store, folder.path(), &["a.NEF"]);
        let check = SaveCheck::after(store.fence_saves(), store.unsaved());
        let (finished, answers) = mpsc::channel();
        std::thread::spawn(move || finished.send(check.refuse_unsaved(&photo)));

        assert!(answers.recv_timeout(Duration::from_millis(100)).is_err());
        store.release(Vec::new(), Vec::new());

        assert_eq!(answers.recv_timeout(Duration::from_secs(30)), Ok(Ok(())));
        assert!(folder.path().join("a.xmp").exists());
    }

    #[test]
    fn the_memory_store_has_no_save_wave_and_its_fence_has_already_passed() {
        let mut store = MemoryStore::default();
        store.save(Path::new("a.NEF"), a_rating());

        assert_eq!(store.save_wave(), None);
        store.fence_saves().wait();
    }
}
