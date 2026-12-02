use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cull_core::ImageId;
use cull_transfer::{JobId, UploadEvent, UploadJob, UploadQueue};
use rune::Waker;

use crate::upload::work::{
    NoticeSink, PendingCopy, PrepareUpload, PreparedUpload, WorkNotice, relay_queue_events,
    save_copy_in_background, start_prepare_worker,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UploadMark {
    Sending,
    Sent,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UploadPhase {
    Queued,
    Sending,
    Retrying(u32),
    Succeeded,
    Skipped,
    Failed,
    Canceled,
}

impl UploadPhase {
    pub(crate) fn is_finished(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Skipped | Self::Failed | Self::Canceled
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UploadJobView {
    pub(crate) job: JobId,
    pub(crate) file_name: String,
    pub(crate) destination_name: String,
    pub(crate) phase: UploadPhase,
    pub(crate) bytes_sent: u64,
    pub(crate) bytes_total: u64,
    pub(crate) failure: Option<String>,
}

impl UploadJobView {
    pub(crate) fn fraction(&self) -> f32 {
        match self.bytes_total {
            0 => 0.0,
            total => self.bytes_sent as f32 / total as f32,
        }
    }
}

pub(crate) struct QueuedUpload {
    pub(crate) photo: usize,
    pub(crate) job: UploadJob,
    pub(crate) display_name: String,
    pub(crate) destination_name: String,
    pub(crate) temporary_file: Option<PathBuf>,
    pub(crate) log_folder: Option<PathBuf>,
    pub(crate) copy_folder: Option<PathBuf>,
}

pub(crate) struct Uploads {
    queue: UploadQueue,
    shutdown_handle: Option<UploadQueue>,
    incoming: Arc<Mutex<Vec<WorkNotice>>>,
    queue_events: Option<Receiver<UploadEvent>>,
    prepare_requests: Option<mpsc::Sender<PrepareUpload>>,
    prepare_worker: Option<JoinHandle<()>>,
    pub(crate) jobs: Vec<UploadJobView>,
    job_photos: HashMap<JobId, usize>,
    temporary_files: HashMap<JobId, PathBuf>,
    log_folders: HashMap<JobId, PathBuf>,
    pending_copies: HashMap<JobId, PendingCopy>,
    marks: HashMap<ImageId, UploadMark>,
    waker: Option<Waker>,
}

impl Uploads {
    pub(crate) fn new() -> Self {
        let (events, queue_events) = mpsc::channel();
        let queue = UploadQueue::start(events);
        Self {
            shutdown_handle: Some(queue.clone()),
            queue,
            incoming: Arc::new(Mutex::new(Vec::new())),
            queue_events: Some(queue_events),
            prepare_requests: None,
            prepare_worker: None,
            jobs: Vec::new(),
            job_photos: HashMap::new(),
            temporary_files: HashMap::new(),
            log_folders: HashMap::new(),
            pending_copies: HashMap::new(),
            marks: HashMap::new(),
            waker: None,
        }
    }

    pub(crate) fn sink(&self) -> NoticeSink {
        NoticeSink::new(self.incoming.clone(), self.waker.clone())
    }

    pub(crate) fn connect_waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        let Some(events) = self.queue_events.take() else {
            return;
        };
        let sink = self.sink();
        if let Err(failure) = std::thread::Builder::new()
            .name("upload-events".into())
            .spawn(move || relay_queue_events(events, sink))
        {
            eprintln!("upload events: {failure}; progress arrives on the next frame");
        }
    }

    pub(crate) fn enqueue(&mut self, upload: QueuedUpload) -> JobId {
        let copy = upload.copy_folder.map(|folder| PendingCopy {
            source: upload.job.local_path.clone(),
            folder,
            file_name: upload.display_name.clone(),
            delete_source: upload.temporary_file.is_some(),
        });
        let job_id = self.queue.enqueue(upload.job);
        if let Some(copy) = copy {
            self.pending_copies.insert(job_id, copy);
        }
        if let Some(path) = upload.temporary_file {
            self.temporary_files.insert(job_id, path);
        }
        if let Some(folder) = upload.log_folder {
            self.log_folders.insert(job_id, folder);
        }
        self.job_photos.insert(job_id, upload.photo);
        self.jobs.push(UploadJobView {
            job: job_id,
            file_name: upload.display_name,
            destination_name: upload.destination_name,
            phase: UploadPhase::Queued,
            bytes_sent: 0,
            bytes_total: 0,
            failure: None,
        });
        job_id
    }

    pub(crate) fn enqueue_prepared(&mut self, prepared: PreparedUpload) -> JobId {
        let job = UploadJob {
            local_path: prepared.local_path.clone(),
            destination: prepared.target.destination,
            remote_file_name: Some(prepared.remote_file_name.clone()),
            if_exists: prepared.target.if_exists,
        };
        self.enqueue(QueuedUpload {
            photo: prepared.photo,
            job,
            display_name: prepared.remote_file_name,
            destination_name: prepared.target.destination_name,
            temporary_file: prepared.is_temporary.then_some(prepared.local_path),
            log_folder: prepared.target.log_folder,
            copy_folder: prepared.copy_folder,
        })
    }

    pub(crate) fn prepare(&mut self, request: PrepareUpload) -> Result<(), String> {
        if self.prepare_requests.is_none() {
            let (requests, worker) = match start_prepare_worker(self.sink()) {
                Some(started) => started,
                None => return Err("cannot start the preparation worker".to_owned()),
            };
            self.prepare_worker = Some(worker);
            self.prepare_requests = Some(requests);
        }
        match &self.prepare_requests {
            Some(requests) => requests
                .send(request)
                .map_err(|_| "the preparation worker stopped".into()),
            None => Err("the preparation worker stopped".into()),
        }
    }

    pub(crate) fn cancel(&self, job: JobId) {
        self.queue.cancel(job);
    }

    pub(crate) fn retry(&self, job: JobId) {
        self.queue.retry(job);
    }

    pub(crate) fn take_notices(&mut self) -> Vec<WorkNotice> {
        match self.incoming.lock() {
            Ok(mut pending) => std::mem::take(&mut *pending),
            Err(_) => Vec::new(),
        }
    }

    pub(crate) fn jobs(&self) -> &[UploadJobView] {
        &self.jobs
    }

    pub(crate) fn unfinished_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| !job.phase.is_finished())
            .count()
    }

    pub(crate) fn sending_fraction(&self) -> Option<f32> {
        let sending: Vec<f32> = self
            .jobs
            .iter()
            .filter(|job| matches!(job.phase, UploadPhase::Sending | UploadPhase::Retrying(_)))
            .map(|job| job.fraction())
            .collect();
        match sending.is_empty() {
            true => None,
            false => Some(sending.iter().sum::<f32>() / sending.len() as f32),
        }
    }

    pub(crate) fn mark_of(&self, photo: ImageId) -> Option<UploadMark> {
        self.marks.get(&photo).copied()
    }

    pub(crate) fn photo_of(&self, job: JobId) -> Option<usize> {
        self.job_photos.get(&job).copied()
    }

    #[cfg(test)]
    pub(crate) fn staged_file_count(&self) -> usize {
        self.temporary_files.len()
    }

    pub(crate) fn clear_sending_mark(&mut self, photo: ImageId) {
        if self.marks.get(&photo) == Some(&UploadMark::Sending) {
            self.marks.remove(&photo);
        }
    }

    pub(crate) fn set_mark(&mut self, photo: ImageId, mark: UploadMark) {
        if self.marks.get(&photo) != Some(&UploadMark::Sent) {
            self.marks.insert(photo, mark);
        }
    }

    pub(crate) fn forget_temporary_file(&mut self, job: JobId) {
        if let Some(path) = self.temporary_files.remove(&job) {
            std::fs::remove_file(path).ok();
        }
    }

    pub(crate) fn save_the_copy_of_a_sent_file(&mut self, job: JobId) {
        let Some(copy) = self.pending_copies.remove(&job) else {
            self.forget_temporary_file(job);
            return;
        };
        self.temporary_files.remove(&job);
        save_copy_in_background(copy, self.sink());
    }

    pub(crate) fn forget_the_copy_of_a_skipped_file(&mut self, job: JobId) {
        self.pending_copies.remove(&job);
        self.forget_temporary_file(job);
    }

    pub(crate) fn log_folder_of(&self, job: JobId) -> Option<&std::path::Path> {
        self.log_folders.get(&job).map(PathBuf::as_path)
    }

    pub(crate) fn view_of(&self, job: JobId) -> Option<&UploadJobView> {
        self.jobs.iter().find(|view| view.job == job)
    }

    pub(crate) fn apply(&mut self, event: &UploadEvent) -> bool {
        let Some(view) = self
            .jobs
            .iter_mut()
            .find(|view| view.job == event_job(event))
        else {
            return false;
        };
        match event {
            UploadEvent::Queued { .. } => view.phase = UploadPhase::Queued,
            UploadEvent::Started { .. } => view.phase = UploadPhase::Sending,
            UploadEvent::Progress {
                bytes_sent,
                bytes_total,
                ..
            } => {
                view.phase = UploadPhase::Sending;
                view.bytes_sent = *bytes_sent;
                view.bytes_total = *bytes_total;
            }
            UploadEvent::Retrying { attempt, .. } => view.phase = UploadPhase::Retrying(*attempt),
            UploadEvent::Succeeded { .. } => view.phase = UploadPhase::Succeeded,
            UploadEvent::Skipped { .. } => view.phase = UploadPhase::Skipped,
            UploadEvent::Failed { reason, .. } => {
                view.phase = UploadPhase::Failed;
                view.failure = Some(reason.clone());
            }
            UploadEvent::Canceled { .. } => view.phase = UploadPhase::Canceled,
        }
        true
    }
}

impl Drop for Uploads {
    fn drop(&mut self) {
        self.prepare_requests = None;
        if let Some(worker) = self.prepare_worker.take() {
            worker.join().ok();
        }
        if let Some(queue) = self.shutdown_handle.take() {
            queue.shutdown();
        }
        for path in self.temporary_files.values() {
            std::fs::remove_file(path).ok();
        }
    }
}

pub(crate) fn event_job(event: &UploadEvent) -> JobId {
    match event {
        UploadEvent::Queued { job, .. }
        | UploadEvent::Started { job, .. }
        | UploadEvent::Progress { job, .. }
        | UploadEvent::Succeeded { job, .. }
        | UploadEvent::Skipped { job, .. }
        | UploadEvent::Failed { job, .. }
        | UploadEvent::Retrying { job, .. }
        | UploadEvent::Canceled { job, .. } => *job,
    }
}
