use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cull_core::ImageId;
use cull_transfer::{JobId, UploadEvent, UploadJob, UploadQueue};
use rune::Waker;

use crate::upload::work::{
    NoticeSink, PrepareUpload, PreparedUpload, WorkNotice, file_name_of, relay_queue_events,
    start_prepare_worker,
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
    Failed,
    Canceled,
}

impl UploadPhase {
    pub(crate) fn is_finished(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Canceled)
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

    pub(crate) fn enqueue(
        &mut self,
        photo: usize,
        job: UploadJob,
        display_name: String,
        destination_name: String,
        temporary_file: Option<PathBuf>,
    ) -> JobId {
        let job_id = self.queue.enqueue(job);
        if let Some(path) = temporary_file {
            self.temporary_files.insert(job_id, path);
        }
        self.job_photos.insert(job_id, photo);
        self.jobs.push(UploadJobView {
            job: job_id,
            file_name: display_name,
            destination_name,
            phase: UploadPhase::Queued,
            bytes_sent: 0,
            bytes_total: 0,
            failure: None,
        });
        job_id
    }

    pub(crate) fn enqueue_prepared(&mut self, photo: usize, prepared: PreparedUpload) {
        let display_name = prepared
            .remote_file_name
            .clone()
            .unwrap_or_else(|| file_name_of(&prepared.local_path));
        let job = UploadJob {
            local_path: prepared.local_path.clone(),
            destination: prepared.destination,
            remote_file_name: prepared.remote_file_name,
        };
        self.enqueue(
            photo,
            job,
            display_name,
            prepared.destination_name,
            Some(prepared.local_path),
        );
    }

    pub(crate) fn prepare_resized(&mut self, request: PrepareUpload) -> Result<(), String> {
        if self.prepare_requests.is_none() {
            let (requests, worker) = match start_prepare_worker(self.sink()) {
                Some(started) => started,
                None => return Err("cannot start the resize worker".to_owned()),
            };
            self.prepare_worker = Some(worker);
            self.prepare_requests = Some(requests);
        }
        match &self.prepare_requests {
            Some(requests) => requests
                .send(request)
                .map_err(|_| "the resize worker stopped".into()),
            None => Err("the resize worker stopped".into()),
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
    }
}

fn event_job(event: &UploadEvent) -> JobId {
    match event {
        UploadEvent::Queued { job, .. }
        | UploadEvent::Started { job, .. }
        | UploadEvent::Progress { job, .. }
        | UploadEvent::Succeeded { job, .. }
        | UploadEvent::Failed { job, .. }
        | UploadEvent::Retrying { job, .. }
        | UploadEvent::Canceled { job, .. } => *job,
    }
}
