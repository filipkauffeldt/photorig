mod following;
mod jobs_by_photo;
mod marks;
mod preparing;
mod saved_destinations;
mod saved_queue;
mod second_half;
mod send_history;
#[cfg(test)]
mod test_uploads;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use photorig_transfer::{
    JobId, QueueOptions, TrustedHostKeys, UploadEvent, UploadJob, UploadQueue,
};
use rune::Waker;

use self::jobs_by_photo::JobsByPhoto;
pub(crate) use self::marks::{UploadMark, UploadMarks};
pub(crate) use self::preparing::{CanceledPreparation, Preparations};
use self::saved_destinations::SavedDestinations;
use self::saved_queue::{SavedQueue, saved_phase_of};
pub(crate) use self::second_half::{AlreadyTaken, HeldJob, PresetKey};
use self::send_history::SendHistory;
use crate::saved_state::StateWriter;
use crate::send::PlannedFile;
use crate::upload::marks_file::SendAttempt;
use crate::upload::work::{
    NoticeSink, PendingCopy, WorkNotice, relay_queue_events, save_copy_in_background,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UploadPhase {
    Preparing,
    Queued,
    Sending,
    Retrying(u32),
    Waiting,
    Succeeded,
    Skipped,
    Failed,
    Canceled,
    // Its file is gone, or cannot be told from another photo's: it is never tried again.
    Unsendable,
}

impl UploadPhase {
    fn is_moving(self) -> bool {
        matches!(self, Self::Preparing | Self::Sending | Self::Retrying(_))
    }

    pub(crate) fn is_finished(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Skipped | Self::Failed | Self::Canceled | Self::Unsendable
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FailedUpload {
    pub(crate) file_name: String,
    pub(crate) reason: String,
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

#[derive(Clone)]
pub(crate) struct QueuedUpload {
    pub(crate) photo: PathBuf,
    pub(crate) job: UploadJob,
    pub(crate) planned: PlannedFile,
    pub(crate) destination_name: String,
    pub(crate) preset_id: Option<String>,
    pub(crate) temporary_file: Option<PathBuf>,
    pub(crate) log_folder: Option<PathBuf>,
    pub(crate) copy_folder: Option<PathBuf>,
}

impl QueuedUpload {
    fn needs_preparing(&self) -> bool {
        let prepared = (self.temporary_file.as_deref()).is_some_and(Path::exists);
        !self.planned.is_sent_as_it_is() && !prepared
    }
}

#[cfg(test)]
impl QueuedUpload {
    pub(crate) fn an_untouched_file(
        photo: PathBuf,
        job: UploadJob,
        remote_file_name: &str,
        destination_name: &str,
    ) -> Self {
        let planned = PlannedFile {
            source: job.local_path.clone(),
            metadata_source: None,
            content: crate::send::Content::Original,
            remote_file_name: remote_file_name.to_owned(),
        };
        Self {
            photo,
            job,
            planned,
            destination_name: destination_name.to_owned(),
            preset_id: None,
            temporary_file: None,
            log_folder: None,
            copy_folder: None,
        }
    }
}

struct Recipe {
    upload: QueuedUpload,
    send_history: SendHistory,
}

pub(crate) struct Uploads {
    queue: UploadQueue,
    shutdown_handle: Option<UploadQueue>,
    incoming: Arc<Mutex<Vec<WorkNotice>>>,
    queue_events: Option<Receiver<UploadEvent>>,
    pub(crate) preparations: Preparations,
    jobs: Vec<UploadJobView>,
    jobs_revision: u64,
    recipes: HashMap<JobId, Recipe>,
    jobs_by_photo: JobsByPhoto,
    temporary_files: HashMap<JobId, PathBuf>,
    handed_to_the_queue: HashSet<JobId>,
    held_in_the_queue: HashSet<JobId>,
    without_a_file: HashMap<JobId, &'static str>,
    saved_destinations: SavedDestinations,
    pending_copies: HashMap<JobId, PendingCopy>,
    pub(crate) marks: UploadMarks,
    pub(crate) saved_queue: SavedQueue,
    waker: Option<Waker>,
    failed_uploads: Vec<FailedUpload>,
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
            preparations: Preparations::new(),
            jobs: Vec::new(),
            jobs_revision: 0,
            recipes: HashMap::new(),
            jobs_by_photo: JobsByPhoto::default(),
            temporary_files: HashMap::new(),
            handed_to_the_queue: HashSet::new(),
            held_in_the_queue: HashSet::new(),
            without_a_file: HashMap::new(),
            saved_destinations: SavedDestinations::default(),
            pending_copies: HashMap::new(),
            marks: UploadMarks::default(),
            saved_queue: SavedQueue::new(),
            waker: None,
            failed_uploads: Vec::new(),
        }
    }

    pub(crate) fn use_trusted_host_keys(&mut self, trusted_host_keys: Option<TrustedHostKeys>) {
        debug_assert!(
            self.recipes.is_empty(),
            "queued jobs stay with the old queue"
        );
        let (events, queue_events) = mpsc::channel();
        let options = QueueOptions {
            trusted_host_keys,
            ..QueueOptions::default()
        };
        let queue = UploadQueue::start_with(events, options);
        self.shutdown_handle = Some(queue.clone());
        self.queue = queue;
        self.queue_events = Some(queue_events);
    }

    pub(crate) fn user_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .recipes
            .values()
            .map(|recipe| recipe.upload.job.destination.username.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    pub(crate) fn sink(&self) -> NoticeSink {
        NoticeSink::new(self.incoming.clone(), self.waker.clone())
    }

    pub(crate) fn keep_saved_by(
        &mut self,
        writer: StateWriter,
        marks_oldest_first: Vec<(PathBuf, SendAttempt)>,
    ) {
        self.marks.restore(marks_oldest_first, writer.clone());
        self.saved_queue.keep_the_queue_in(writer);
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
        let job_id = self.queue.reserve_job_id();
        self.enqueue_as(job_id, upload);
        job_id
    }

    fn enqueue_as(&mut self, job_id: JobId, upload: QueuedUpload) {
        let job = upload.job.clone();
        let send_history = SendHistory::default();
        self.register(job_id, upload, UploadPhase::Queued, None, send_history);
        self.hand_to_the_queue(job_id, job);
    }

    fn hand_to_the_queue(&mut self, job_id: JobId, job: UploadJob) {
        if let Some(recipe) = self.recipes.get(&job_id) {
            (self.saved_destinations).tell_where_it_points(&self.queue, job_id, &recipe.upload);
        }
        self.handed_to_the_queue.insert(job_id);
        self.queue.enqueue_with_id(job_id, job);
    }

    fn register(
        &mut self,
        job_id: JobId,
        upload: QueuedUpload,
        phase: UploadPhase,
        failure: Option<String>,
        send_history: SendHistory,
    ) {
        self.remember_the_copy_to_save(job_id, &upload);
        let replaced_copy = match &upload.temporary_file {
            Some(path) => (self.temporary_files.insert(job_id, path.clone()))
                .filter(|earlier| earlier != path),
            None => self.temporary_files.remove(&job_id),
        };
        if let Some(replaced_copy) = replaced_copy {
            std::fs::remove_file(replaced_copy).ok();
        }
        self.show_in_the_list(job_id, &upload, phase, failure);
        if let Some(replaced) = self.recipes.get(&job_id) {
            self.jobs_by_photo.remove(&replaced.upload.photo, job_id);
        }
        self.jobs_by_photo.add(&upload.photo, job_id);
        self.recipes.insert(
            job_id,
            Recipe {
                upload,
                send_history,
            },
        );
        self.saved_queue.note_a_change();
    }

    fn remember_the_copy_to_save(&mut self, job_id: JobId, upload: &QueuedUpload) {
        match upload.copy_folder.clone() {
            Some(folder) => {
                self.pending_copies.insert(
                    job_id,
                    PendingCopy {
                        source: upload.job.local_path.clone(),
                        folder,
                        file_name: upload.planned.remote_file_name.clone(),
                        delete_source: upload.temporary_file.is_some(),
                    },
                );
            }
            None => {
                self.pending_copies.remove(&job_id);
            }
        }
    }

    fn show_in_the_list(
        &mut self,
        job_id: JobId,
        upload: &QueuedUpload,
        phase: UploadPhase,
        failure: Option<String>,
    ) {
        match self.jobs.iter_mut().find(|view| view.job == job_id) {
            Some(view) => {
                view.phase = phase;
                view.failure = failure;
            }
            None => {
                self.jobs.push(UploadJobView {
                    job: job_id,
                    file_name: upload.planned.remote_file_name.clone(),
                    destination_name: upload.destination_name.clone(),
                    phase,
                    bytes_sent: 0,
                    bytes_total: 0,
                    failure,
                });
                self.jobs_revision += 1;
            }
        }
    }

    pub(crate) fn cancel(&self, job: JobId) {
        self.queue.cancel(job);
    }

    pub(crate) fn failed_jobs(&self) -> impl Iterator<Item = JobId> + '_ {
        (self.jobs.iter())
            .filter(|job| job.phase == UploadPhase::Failed)
            .map(|job| job.job)
    }

    pub(crate) fn take_notices(&mut self) -> Vec<WorkNotice> {
        let pending = match self.incoming.lock() {
            Ok(mut pending) => std::mem::take(&mut *pending),
            Err(_) => Vec::new(),
        };
        let (canceled, current): (Vec<_>, Vec<_>) =
            (pending.into_iter()).partition(WorkNotice::is_from_canceled_work);
        canceled.into_iter().for_each(WorkNotice::discard);
        current
    }

    pub(crate) fn remember_failed_upload(&mut self, file_name: String, reason: String) {
        self.failed_uploads.push(FailedUpload { file_name, reason });
    }

    pub(crate) fn failed_uploads(&self) -> &[FailedUpload] {
        &self.failed_uploads
    }

    pub(crate) fn clear_failed_uploads(&mut self) {
        self.failed_uploads.clear();
    }

    pub(crate) fn jobs(&self) -> &[UploadJobView] {
        &self.jobs
    }

    pub(crate) fn jobs_revision(&self) -> u64 {
        self.jobs_revision
    }

    pub(crate) fn replace_jobs(&mut self, jobs: Vec<UploadJobView>) {
        self.jobs = jobs;
        self.jobs_revision += 1;
    }

    #[cfg(test)]
    pub(crate) fn forget_every_job(&mut self) {
        self.jobs.clear();
        self.recipes.clear();
        self.jobs_by_photo.clear();
        self.jobs_revision += 1;
    }

    #[cfg(test)]
    pub(crate) fn push_job(&mut self, job: UploadJobView) {
        self.jobs.push(job);
        self.jobs_revision += 1;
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
            .filter(|job| {
                matches!(
                    job.phase,
                    UploadPhase::Sending | UploadPhase::Retrying(_) | UploadPhase::Waiting
                )
            })
            .map(|job| job.fraction())
            .collect();
        match sending.is_empty() {
            true => None,
            false => Some(sending.iter().sum::<f32>() / sending.len() as f32),
        }
    }

    pub(crate) fn photo_of(&self, job: JobId) -> Option<PathBuf> {
        self.recipes
            .get(&job)
            .map(|recipe| recipe.upload.photo.clone())
            .or_else(|| self.preparations.photo_being_planned(job).cloned())
    }

    #[cfg(test)]
    pub(crate) fn staged_file_count(&self) -> usize {
        self.temporary_files.len()
    }

    pub(crate) fn forget_temporary_file(&mut self, job: JobId) {
        if let Some(path) = self.temporary_files.remove(&job) {
            std::fs::remove_file(path).ok();
        }
    }

    pub(crate) fn save_the_copy_of_a_sent_file(&mut self, job: JobId) {
        if self.handed_to_the_queue.contains(&job) || self.held_in_the_queue.contains(&job) {
            return;
        }
        let Some(copy) = self.pending_copies.remove(&job) else {
            self.forget_temporary_file(job);
            return;
        };
        self.temporary_files.remove(&job);
        save_copy_in_background(copy, self.sink());
    }

    pub(crate) fn forget_the_copy_of_a_skipped_file(&mut self, job: JobId) {
        if self.handed_to_the_queue.contains(&job) {
            return;
        }
        self.pending_copies.remove(&job);
        self.forget_temporary_file(job);
    }

    pub(crate) fn log_folder_of(&self, job: JobId) -> Option<&std::path::Path> {
        self.recipes
            .get(&job)
            .and_then(|recipe| recipe.upload.log_folder.as_deref())
    }

    pub(crate) fn view_of(&self, job: JobId) -> Option<&UploadJobView> {
        self.jobs.iter().find(|view| view.job == job)
    }

    pub(crate) fn apply(&mut self, event: &UploadEvent) -> bool {
        let job = event_job(event);
        if matches!(event, UploadEvent::Queued { .. }) {
            self.handed_to_the_queue.remove(&job);
        }
        let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) else {
            return false;
        };
        if view.phase == UploadPhase::Unsendable {
            return false;
        }
        let phase_before = view.phase;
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
            UploadEvent::Waiting { reason, .. } => {
                view.phase = UploadPhase::Waiting;
                view.failure = Some(reason.clone());
            }
            UploadEvent::Succeeded { .. } => view.phase = UploadPhase::Succeeded,
            UploadEvent::Skipped { .. } => view.phase = UploadPhase::Skipped,
            UploadEvent::Failed { reason, .. } => {
                view.phase = UploadPhase::Failed;
                view.failure = Some(reason.clone());
            }
            UploadEvent::Canceled { .. } => view.phase = UploadPhase::Canceled,
        }
        let phase = view.phase;
        let history_grew =
            (self.recipes.get_mut(&job)).is_some_and(|recipe| recipe.send_history.note(event));
        // A server waited for reports again and again, and the saved queue has nothing new to say.
        if history_grew || saved_phase_of(phase) != saved_phase_of(phase_before) {
            self.saved_queue.note_a_change();
        }
        self.end_an_upload_without_its_file(job);
        true
    }
}

impl Drop for Uploads {
    fn drop(&mut self) {
        self.save_the_queue_and_wait();
        self.preparations.stop_and_wait();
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
        | UploadEvent::Waiting { job, .. }
        | UploadEvent::Canceled { job, .. } => *job,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::uploads::test_uploads::queued_render_of;

    #[test]
    fn a_send_that_ends_before_its_replacement_is_queued_leaves_the_new_copy() {
        let folder = tempfile::tempdir().unwrap();
        let new_copy = folder.path().join("new.jpg");
        std::fs::write(&new_copy, b"jpeg").unwrap();
        let mut uploads = Uploads::new();
        let job = uploads.enqueue(queued_render_of("/photos/1.NEF", "agency"));
        let queued = UploadEvent::Queued {
            job,
            file_name: "1.NEF".into(),
        };
        uploads.apply(&queued);
        let mut replacement = queued_render_of("/photos/1.NEF", "agency");
        replacement.temporary_file = Some(new_copy.clone());
        uploads.enqueue_as(job, replacement);

        uploads.save_the_copy_of_a_sent_file(job);

        assert!(new_copy.exists());
        uploads.apply(&queued);
        uploads.save_the_copy_of_a_sent_file(job);
        assert!(!new_copy.exists());
    }
}
