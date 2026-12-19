use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use photorig_core::MetadataFields;
use photorig_meta::{MetaError, PhotoMetadata, write_photo_metadata};
use rune::Waker;

use super::background_read::ReadMetadata;
use super::in_camera_rating::read_photo_metadata_showing_the_in_camera_rating;

pub(crate) struct SaveFailure {
    pub(crate) photo: PathBuf,
    pub(crate) source: MetaError,
}

pub(crate) struct SaveFence(Option<Receiver<()>>);

impl SaveFence {
    pub(crate) fn already_passed() -> Self {
        Self(None)
    }

    pub(crate) fn wait(self) {
        if let Some(passed) = self.0 {
            passed.recv().ok();
        }
    }
}

pub(crate) trait MetadataStore {
    fn load(&self, photo: &Path) -> photorig_meta::Result<PhotoMetadata>;
    fn background_reader(&self) -> ReadMetadata;
    fn save(&mut self, photo: &Path, metadata: PhotoMetadata);
    fn take_save_failures(&mut self) -> Vec<SaveFailure> {
        Vec::new()
    }
    fn wake_through(&mut self, _waker: Waker) {}
    fn wait_for_saves(&mut self) {}
    fn fence_saves(&mut self) -> SaveFence {
        SaveFence::already_passed()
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
}

impl MetadataStore for MemoryStore {
    fn load(&self, photo: &Path) -> photorig_meta::Result<PhotoMetadata> {
        let unsaved = || PhotoMetadata {
            fields: self.fields_of_unsaved_photos.clone(),
            ..PhotoMetadata::default()
        };
        Ok(self.saved.get(photo).cloned().unwrap_or_else(unsaved))
    }

    fn background_reader(&self) -> ReadMetadata {
        let snapshot = MemoryStore {
            fields_of_unsaved_photos: self.fields_of_unsaved_photos.clone(),
            saved: self.saved.clone(),
        };
        Box::new(move |photo| snapshot.load(photo))
    }

    fn save(&mut self, photo: &Path, metadata: PhotoMetadata) {
        self.saved.insert(photo.to_owned(), metadata);
    }
}

enum Job {
    Write(PathBuf, Box<PhotoMetadata>),
    Report(Sender<()>),
    WakeThrough(Waker),
}

pub(crate) struct SidecarStore {
    jobs: Option<Sender<Job>>,
    failures: Receiver<SaveFailure>,
    failure_sender: Sender<SaveFailure>,
    writer: Option<JoinHandle<()>>,
}

impl SidecarStore {
    pub(crate) fn new() -> Self {
        let (job_sender, jobs) = mpsc::channel();
        let (failure_sender, failures) = mpsc::channel();
        let reports = failure_sender.clone();
        let writer = std::thread::Builder::new()
            .name("metadata-writer".into())
            .spawn(move || write_each(jobs, reports));
        if let Err(error) = &writer {
            eprintln!("metadata: {error}; saving on the UI thread");
        }
        Self {
            jobs: writer.is_ok().then_some(job_sender),
            failures,
            failure_sender,
            writer: writer.ok(),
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
        read_photo_metadata_showing_the_in_camera_rating(photo)
    }

    fn background_reader(&self) -> ReadMetadata {
        Box::new(read_photo_metadata_showing_the_in_camera_rating)
    }

    fn save(&mut self, photo: &Path, metadata: PhotoMetadata) {
        let job = Job::Write(photo.to_owned(), Box::new(metadata));
        if let Err(Job::Write(photo, metadata)) = self.send(job) {
            write_or_report(photo, &metadata, &self.failure_sender);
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
            Ok(()) => SaveFence(Some(passed)),
            Err(_) => SaveFence::already_passed(),
        }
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

fn write_each(jobs: Receiver<Job>, failures: Sender<SaveFailure>) {
    let mut waker: Option<Waker> = None;
    for job in jobs {
        match job {
            Job::Write(photo, metadata) => {
                if write_or_report(photo, &metadata, &failures)
                    && let Some(wake) = &waker
                {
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

fn write_or_report(
    photo: PathBuf,
    metadata: &PhotoMetadata,
    failures: &Sender<SaveFailure>,
) -> bool {
    let Err(source) = write_photo_metadata(&photo, metadata) else {
        return false;
    };
    failures.send(SaveFailure { photo, source }).is_ok()
}
