use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use photorig_core::MetadataFields;
use photorig_meta::{MetaError, MetadataChange, PhotoMetadata};
use rune::Waker;

use super::background_read::ReadMetadata;
use super::in_camera_rating::{
    read_photo_metadata_showing_the_in_camera_rating, write_change_keeping_the_in_camera_rating,
};
use crate::work_gate::WorkGate;

pub(crate) struct SaveFailure {
    pub(crate) photo: PathBuf,
    pub(crate) source: MetaError,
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
    fn save(&mut self, photo: &Path, change: MetadataChange);
    fn take_save_failures(&mut self) -> Vec<SaveFailure> {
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

enum Job {
    Write(PathBuf, Box<MetadataChange>),
    Report(Sender<()>),
    WakeThrough(Waker),
}

pub(crate) struct SidecarStore {
    jobs: Option<Sender<Job>>,
    failures: Receiver<SaveFailure>,
    failure_sender: Sender<SaveFailure>,
    writer: Option<JoinHandle<()>>,
    counts: Arc<SaveCounts>,
    reads_wait_for: SaveFence,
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
        let (job_sender, jobs) = mpsc::channel();
        let (failure_sender, failures) = mpsc::channel();
        let reports = failure_sender.clone();
        let counts = Arc::new(SaveCounts::default());
        let written = counts.clone();
        let writer = std::thread::Builder::new()
            .name("metadata-writer".into())
            .spawn(move || write_each(jobs, reports, &written, &gate));
        if let Err(error) = &writer {
            eprintln!("metadata: {error}; saving on the UI thread");
        }
        Self {
            jobs: writer.is_ok().then_some(job_sender),
            failures,
            failure_sender,
            writer: writer.ok(),
            counts,
            reads_wait_for: SaveFence::already_passed(),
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
        read_photo_metadata_showing_the_in_camera_rating(photo)
    }

    fn background_reader(&self) -> ReadMetadata {
        let saves_flushed = self.reads_wait_for.clone();
        Box::new(move |photo| {
            saves_flushed.wait();
            read_photo_metadata_showing_the_in_camera_rating(photo)
        })
    }

    fn save(&mut self, photo: &Path, change: MetadataChange) {
        self.counts.note_queued();
        let job = Job::Write(photo.to_owned(), Box::new(change));
        if let Err(Job::Write(photo, change)) = self.send(job) {
            write_or_report(photo, &change, &self.failure_sender);
            self.counts.note_written();
        }
    }

    fn take_save_failures(&mut self) -> Vec<SaveFailure> {
        self.failures.try_iter().collect()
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

fn write_each(
    jobs: Receiver<Job>,
    failures: Sender<SaveFailure>,
    counts: &SaveCounts,
    gate: &WorkGate,
) {
    let mut waker: Option<Waker> = None;
    for job in jobs {
        match job {
            Job::Write(photo, change) => {
                gate.wait_while_held();
                write_or_report(photo, &change, &failures);
                counts.note_written();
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

fn write_or_report(photo: PathBuf, change: &MetadataChange, failures: &Sender<SaveFailure>) {
    if let Err(source) = write_change_keeping_the_in_camera_rating(&photo, change) {
        failures.send(SaveFailure { photo, source }).ok();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use photorig_core::Rating;

    use super::*;

    fn a_rating() -> MetadataChange {
        MetadataChange::of_rating(Rating(3))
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
        assert_eq!(store.take_save_failures().len(), 1);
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
    fn the_memory_store_has_no_save_wave_and_its_fence_has_already_passed() {
        let mut store = MemoryStore::default();
        store.save(Path::new("a.NEF"), a_rating());

        assert_eq!(store.save_wave(), None);
        store.fence_saves().wait();
    }
}
