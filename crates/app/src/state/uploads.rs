mod saved_destinations;
mod send_history;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use photorig_meta::CodeReplacementSet;
use photorig_transfer::{DestinationPreset, JobId, UploadEvent, UploadJob, UploadQueue};
use rune::Waker;

use self::saved_destinations::SavedDestinations;
use self::send_history::SendHistory;
use crate::file_ops::MovedFile;
use crate::metadata::SaveCheck;
use crate::send::{PlannedFile, restore_planned_file, save_planned_file};
use crate::upload::marks_file::{
    DestinationNames, KeptMark, MarkChange, MarksJournal, ReplayedMarks, SendAttempt, SendDetails,
};
use crate::upload::queue_file::{
    KEPT_SENT_RECORDS, QueueFile, SavedDestination, SavedJob, SavedPhase, SentRecord,
};
use crate::upload::queue_writer::{QueueToWrite, QueueWriter};
use crate::upload::work::{
    CancelFlag, NoticeSink, PendingCopy, PhotoToPlan, PlanPhoto, PrepareFile, PreparePool,
    PrepareUpload, PrepareWork, PreparedUpload, UploadTarget, WorkNotice, file_name_of,
    prepare_worker_limit, relay_queue_events, save_copy_in_background,
};

const SOURCE_MISSING: &str = "source file missing";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UploadMark {
    Sending,
    Waiting,
    Sent,
    Failed,
}

#[derive(Default)]
struct PhotoUploads {
    sends_oldest_first: Vec<SendAttempt>,
    sending: bool,
}

impl PhotoUploads {
    fn shown_mark(&self) -> Option<UploadMark> {
        if self.was_ever_sent() {
            return Some(UploadMark::Sent);
        }
        if self.sending {
            return Some(UploadMark::Sending);
        }
        self.sends_oldest_first.last().map(|_| UploadMark::Failed)
    }

    fn was_ever_sent(&self) -> bool {
        (self.sends_oldest_first.iter()).any(|attempt| attempt.outcome == KeptMark::Sent)
    }

    fn has_sends(&self) -> bool {
        !self.sends_oldest_first.is_empty()
    }

    fn add_send(&mut self, attempt: SendAttempt) {
        self.sends_oldest_first.reserve_exact(1);
        self.sends_oldest_first.push(attempt);
        self.sending = false;
    }
}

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
}

impl UploadPhase {
    fn is_moving(self) -> bool {
        matches!(self, Self::Preparing | Self::Sending | Self::Retrying(_))
    }

    pub(crate) fn is_finished(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Skipped | Self::Failed | Self::Canceled
        )
    }
}

pub(crate) enum CanceledPreparation {
    // The queue still holds the job and reports the cancellation itself.
    OfARetryWhileWaiting,
    BeforePlanning { photo: PathBuf },
    OfFile,
}

pub(crate) struct RefusedPreparation {
    pub(crate) file_name: String,
    pub(crate) reason: String,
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

impl Recipe {
    fn prepare_request(&self, job: JobId) -> PrepareUpload {
        PrepareUpload {
            photo: self.upload.photo.clone(),
            planned: self.upload.planned.clone(),
            // The photo may have been captioned since, so a copy is made again. Only a photo that is
            // out of reach, on an ejected card, goes out as the earlier one.
            already_prepared: self
                .upload
                .temporary_file
                .clone()
                .filter(|file| file.exists() && !self.upload.planned.source.exists()),
            copy_folder: self.upload.copy_folder.clone(),
            target: UploadTarget {
                destination: self.upload.job.destination.clone(),
                destination_name: self.upload.destination_name.clone(),
                preset_id: self.upload.preset_id.clone(),
                if_exists: self.upload.job.if_exists,
                log_folder: self.upload.log_folder.clone(),
            },
            job,
        }
    }
}

pub(crate) struct Uploads {
    queue: UploadQueue,
    shutdown_handle: Option<UploadQueue>,
    incoming: Arc<Mutex<Vec<WorkNotice>>>,
    queue_events: Option<Receiver<UploadEvent>>,
    prepare_pool: PreparePool,
    jobs: Vec<UploadJobView>,
    jobs_revision: u64,
    recipes: HashMap<JobId, Recipe>,
    preparing: HashMap<JobId, CancelFlag>,
    placeholders: HashMap<JobId, PathBuf>,
    unplanned: HashMap<JobId, PhotoToPlan>,
    retried_while_waiting: HashSet<JobId>,
    temporary_files: HashMap<JobId, PathBuf>,
    handed_to_the_queue: HashSet<JobId>,
    saved_destinations: SavedDestinations,
    pending_copies: HashMap<JobId, PendingCopy>,
    marks: HashMap<PathBuf, PhotoUploads>,
    waiting_photos: HashSet<PathBuf>,
    destination_names: DestinationNames,
    marks_journal: Option<MarksJournal>,
    marks_came_from_a_file: bool,
    sent: VecDeque<SentRecord>,
    queue_file: Option<PathBuf>,
    unsaved_changes: bool,
    queue_writer: QueueWriter,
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
            prepare_pool: PreparePool::new(prepare_worker_limit()),
            jobs: Vec::new(),
            jobs_revision: 0,
            recipes: HashMap::new(),
            preparing: HashMap::new(),
            placeholders: HashMap::new(),
            unplanned: HashMap::new(),
            retried_while_waiting: HashSet::new(),
            temporary_files: HashMap::new(),
            handed_to_the_queue: HashSet::new(),
            saved_destinations: SavedDestinations::default(),
            pending_copies: HashMap::new(),
            marks: HashMap::new(),
            waiting_photos: HashSet::new(),
            destination_names: DestinationNames::default(),
            marks_journal: None,
            marks_came_from_a_file: false,
            sent: VecDeque::new(),
            queue_file: None,
            unsaved_changes: false,
            queue_writer: QueueWriter::new(),
            waker: None,
            failed_uploads: Vec::new(),
        }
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
        self.recipes.insert(
            job_id,
            Recipe {
                upload,
                send_history,
            },
        );
        self.unsaved_changes = true;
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

    pub(crate) fn plan_photo(
        &mut self,
        photo: PhotoToPlan,
        check: SaveCheck,
    ) -> Result<(), String> {
        let placeholder = self.queue.reserve_job_id();
        self.jobs.push(UploadJobView {
            job: placeholder,
            file_name: file_name_of(&photo.record.path),
            destination_name: photo.target.destination_name.clone(),
            phase: UploadPhase::Preparing,
            bytes_sent: 0,
            bytes_total: 0,
            failure: None,
        });
        self.jobs_revision += 1;
        self.start_planning(placeholder, photo, check)
            .inspect_err(|_| {
                self.jobs.retain(|view| view.job != placeholder);
                self.jobs_revision += 1;
            })
    }

    fn start_planning(
        &mut self,
        placeholder: JobId,
        photo: PhotoToPlan,
        check: SaveCheck,
    ) -> Result<(), String> {
        let path = photo.record.path.clone();
        let cancel = CancelFlag::default();
        let work = PrepareWork::PlanPhoto(Box::new(PlanPhoto {
            photo,
            placeholder,
            cancel: cancel.clone(),
            check,
        }));
        self.submit(placeholder, work, cancel)?;
        self.placeholders.insert(placeholder, path);
        Ok(())
    }

    pub(crate) fn keep_unplanned(&mut self, placeholder: JobId, photo: PhotoToPlan, reason: &str) {
        self.preparing.remove(&placeholder);
        self.placeholders.remove(&placeholder);
        self.unplanned.insert(placeholder, photo);
        self.show_job_as_failed(placeholder, reason);
    }

    pub(crate) fn start_planned_files(
        &mut self,
        placeholder: JobId,
        files: Vec<QueuedUpload>,
    ) -> Vec<RefusedPreparation> {
        let Some(row) = self.jobs.iter().position(|view| view.job == placeholder) else {
            return Vec::new();
        };
        if self.placeholders.remove(&placeholder).is_none() {
            return Vec::new();
        }
        self.preparing.remove(&placeholder);
        self.jobs.remove(row);
        let first_new_row = self.jobs.len();
        let refused = files
            .into_iter()
            .filter_map(|upload| self.start_planned_file(upload))
            .collect();
        let new_rows: Vec<UploadJobView> = self.jobs.drain(first_new_row..).collect();
        self.jobs.splice(row..row, new_rows);
        self.jobs_revision += 1;
        refused
    }

    fn start_planned_file(&mut self, upload: QueuedUpload) -> Option<RefusedPreparation> {
        if !upload.needs_preparing() {
            self.enqueue(upload);
            return None;
        }
        let file_name = upload.planned.remote_file_name.clone();
        let started = self.start_preparing(upload);
        started
            .err()
            .map(|reason| RefusedPreparation { file_name, reason })
    }

    pub(crate) fn start_preparing(&mut self, upload: QueuedUpload) -> Result<JobId, String> {
        debug_assert!(upload.needs_preparing());
        let job_id = self.queue.reserve_job_id();
        let send_history = SendHistory::default();
        self.register(job_id, upload, UploadPhase::Preparing, None, send_history);
        let request = self.recipes[&job_id].prepare_request(job_id);
        match self.prepare(request, SaveCheck::not_needed()) {
            Ok(()) => Ok(job_id),
            Err(reason) => {
                self.fail_while_waiting(job_id, &reason);
                Err(reason)
            }
        }
    }

    pub(crate) fn enqueue_prepared(&mut self, prepared: PreparedUpload) -> Option<JobId> {
        let job_id = prepared.job;
        if self.preparing.remove(&job_id).is_none() {
            prepared.discard_temporary_file();
            return None;
        }
        let job = UploadJob {
            local_path: prepared.local_path.clone(),
            destination: prepared.target.destination,
            remote_file_name: Some(prepared.planned.remote_file_name.clone()),
            if_exists: prepared.target.if_exists,
        };
        let upload = QueuedUpload {
            photo: prepared.photo,
            job,
            planned: prepared.planned,
            destination_name: prepared.target.destination_name,
            preset_id: prepared.target.preset_id,
            temporary_file: prepared.is_temporary.then_some(prepared.local_path),
            log_folder: prepared.target.log_folder,
            copy_folder: prepared.copy_folder,
        };
        let send_history = self.send_history_of(job_id);
        self.register(
            job_id,
            upload.clone(),
            UploadPhase::Queued,
            None,
            send_history,
        );
        self.hand_to_the_queue(job_id, upload.job);
        Some(job_id)
    }

    fn send_history_of(&self, job: JobId) -> SendHistory {
        (self.recipes.get(&job)).map_or_else(SendHistory::default, |recipe| recipe.send_history)
    }

    fn prepare(&mut self, request: PrepareUpload, check: SaveCheck) -> Result<(), String> {
        let cancel = CancelFlag::default();
        let job = request.job;
        let work = PrepareWork::PrepareFile(Box::new(PrepareFile {
            request,
            cancel: cancel.clone(),
            check,
        }));
        self.submit(job, work, cancel)
    }

    fn submit(&mut self, job: JobId, work: PrepareWork, cancel: CancelFlag) -> Result<(), String> {
        let sink = self.sink();
        self.prepare_pool.submit(work, &sink)?;
        self.preparing.insert(job, cancel);
        Ok(())
    }

    pub(crate) fn cancel(&self, job: JobId) {
        self.queue.cancel(job);
    }

    pub(crate) fn cancel_preparing(&mut self, job: JobId) -> Option<CanceledPreparation> {
        let cancel = self.preparing.remove(&job)?;
        cancel.cancel();
        if let Some(photo) = self.placeholders.remove(&job) {
            self.jobs.retain(|view| view.job != job);
            self.jobs_revision += 1;
            return Some(CanceledPreparation::BeforePlanning { photo });
        }
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Canceled;
        }
        self.unsaved_changes = true;
        if self.retried_while_waiting.remove(&job) {
            self.queue.cancel(job);
            return Some(CanceledPreparation::OfARetryWhileWaiting);
        }
        Some(CanceledPreparation::OfFile)
    }

    pub(crate) fn failed_jobs(&self) -> impl Iterator<Item = JobId> + '_ {
        (self.jobs.iter())
            .filter(|job| job.phase == UploadPhase::Failed)
            .map(|job| job.job)
    }

    pub(crate) fn is_waiting_to_be_prepared(&self, job: JobId) -> bool {
        self.preparing.contains_key(&job)
    }

    pub(crate) fn is_preparing(&self) -> bool {
        !self.preparing.is_empty()
    }

    pub(crate) fn retry(
        &mut self,
        job: JobId,
        check: SaveCheck,
        presets: &[DestinationPreset],
    ) -> Result<(), String> {
        self.take_the_presets_current_settings(job, presets)?;
        let is_waiting = (self.view_of(job)).is_some_and(|view| view.phase == UploadPhase::Waiting);
        match (self.unplanned.get(&job).cloned(), self.recipes.get(&job)) {
            (Some(photo), _) => {
                self.start_planning(job, photo, check)?;
                self.unplanned.remove(&job);
            }
            (None, Some(recipe)) => {
                let request = recipe.prepare_request(job);
                self.prepare(request, check)?;
            }
            (None, None) => return Ok(()),
        }
        if is_waiting {
            self.retried_while_waiting.insert(job);
        } else {
            self.retried_while_waiting.remove(&job);
        }
        self.show_job_as_preparing(job);
        Ok(())
    }

    fn show_job_as_preparing(&mut self, job: JobId) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Preparing;
            view.failure = None;
        }
        self.unsaved_changes = true;
    }

    pub(crate) fn take_notices(&mut self) -> Vec<WorkNotice> {
        match self.incoming.lock() {
            Ok(mut pending) => std::mem::take(&mut *pending),
            Err(_) => Vec::new(),
        }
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

    pub(crate) fn mark_of(&self, photo: &Path) -> Option<UploadMark> {
        let mark = self.marks.get(photo).and_then(PhotoUploads::shown_mark)?;
        match mark {
            UploadMark::Sending if self.waiting_photos.contains(photo) => Some(UploadMark::Waiting),
            mark => Some(mark),
        }
    }

    // A spinner keeps the window drawing, and a server can be waited for during hours. So a photo
    // stands still while its jobs wait, or queue behind waiting ones with nothing else going on.
    pub(crate) fn find_the_waiting_photos(&mut self) {
        self.waiting_photos.clear();
        let a_job_waits = (self.jobs.iter()).any(|job| job.phase == UploadPhase::Waiting);
        if !a_job_waits {
            return;
        }
        let something_moves = self.jobs.iter().any(|job| job.phase.is_moving());
        let (still, moving): (Vec<_>, Vec<_>) = self
            .jobs
            .iter()
            .filter(|job| !job.phase.is_finished())
            .partition(|job| job.phase == UploadPhase::Waiting || !something_moves);
        let photo_of = |view: &UploadJobView| {
            (self.placeholders.get(&view.job))
                .or_else(|| Some(&self.recipes.get(&view.job)?.upload.photo))
        };
        self.waiting_photos
            .extend(still.into_iter().filter_map(photo_of).cloned());
        for photo in moving.into_iter().filter_map(photo_of) {
            self.waiting_photos.remove(photo);
        }
    }

    pub(crate) fn sends_newest_first(&self, photo: &Path) -> impl Iterator<Item = &SendAttempt> {
        (self.marks.get(photo).into_iter())
            .flat_map(|uploads| uploads.sends_oldest_first.iter().rev())
    }

    pub(crate) fn photo_of(&self, job: JobId) -> Option<PathBuf> {
        self.recipes
            .get(&job)
            .map(|recipe| recipe.upload.photo.clone())
            .or_else(|| self.placeholders.get(&job).cloned())
    }

    #[cfg(test)]
    pub(crate) fn hold_back_preparation(&mut self) {
        self.prepare_pool.hold_back_work();
    }

    #[cfg(test)]
    pub(crate) fn take_held_back_work(&self) -> Vec<PrepareWork> {
        self.prepare_pool.take_held_back_work()
    }

    #[cfg(test)]
    pub(crate) fn is_planning(&self) -> bool {
        !self.placeholders.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn staged_file_count(&self) -> usize {
        self.temporary_files.len()
    }

    pub(crate) fn clear_sending_mark(&mut self, photo: &Path) {
        let Some(uploads) = self.marks.get_mut(photo) else {
            return;
        };
        uploads.sending = false;
        if !uploads.has_sends() {
            self.marks.remove(photo);
        }
    }

    pub(crate) fn set_mark(&mut self, photo: PathBuf, mark: UploadMark) {
        match mark {
            UploadMark::Sending => self.mark_sending(photo),
            UploadMark::Waiting => {
                self.waiting_photos.insert(photo.clone());
                self.mark_sending(photo);
            }
            UploadMark::Sent => self.add_send(photo, attempt_without_details(KeptMark::Sent)),
            UploadMark::Failed => self.add_send(photo, attempt_without_details(KeptMark::Failed)),
        }
    }

    pub(crate) fn mark_sending(&mut self, photo: PathBuf) {
        self.marks.entry(photo).or_default().sending = true;
    }

    pub(crate) fn mark_sending_again(&mut self, job: JobId) {
        if let Some(photo) = self.photo_of(job) {
            self.mark_sending(photo);
        }
    }

    pub(crate) fn record_send(&mut self, photo: PathBuf, outcome: KeptMark, destination: &str) {
        let details = SendDetails {
            finished_at: now_to_the_second(),
            destination: self.destination_names.share(destination),
        };
        self.add_send(
            photo,
            SendAttempt {
                outcome,
                details: Some(details),
            },
        );
    }

    pub(crate) fn record_the_send_of(&mut self, job: JobId, outcome: KeptMark) {
        let Some(upload) = self.recipes.get(&job).map(|recipe| &recipe.upload) else {
            return;
        };
        let (photo, destination) = (upload.photo.clone(), upload.destination_name.clone());
        self.record_send(photo, outcome, &destination);
    }

    pub(crate) fn add_send(&mut self, photo: PathBuf, attempt: SendAttempt) {
        self.journal(MarkChange {
            photo: photo.clone(),
            attempt: Some(attempt.clone()),
        });
        self.marks.entry(photo).or_default().add_send(attempt);
    }

    pub(crate) fn keep_marks_in(&mut self, journal: MarksJournal, saved: Option<ReplayedMarks>) {
        if let Some(saved) = saved {
            self.marks_came_from_a_file = true;
            for (photo, attempt) in &saved.oldest_first {
                let uploads = self.marks.entry(photo.clone()).or_default();
                uploads.add_send(attempt.clone());
            }
            if saved.needs_rewriting {
                journal.rewrite(saved.oldest_first);
            }
        }
        self.marks_journal = Some(journal);
    }

    pub(crate) fn carry_marks_along(&mut self, moves: &[MovedFile]) {
        for moved in moves {
            if let Some(uploads) = self.take_marks(&moved.from) {
                self.take_marks(&moved.to);
                self.put_marks(moved.to.clone(), uploads);
            }
        }
    }

    pub(crate) fn forget_marks_of_photos_gone_from(
        &mut self,
        folder: &Path,
        is_listed: impl Fn(&Path) -> bool,
    ) {
        let gone: Vec<PathBuf> = (self.marks.iter())
            .filter(|(photo, uploads)| uploads.has_sends() && photo.parent() == Some(folder))
            .map(|(photo, _)| photo)
            .filter(|photo| !is_listed(photo) && !photo.exists())
            .cloned()
            .collect();
        for photo in gone {
            self.take_marks(&photo);
        }
    }

    fn put_marks(&mut self, photo: PathBuf, uploads: PhotoUploads) {
        for attempt in &uploads.sends_oldest_first {
            self.journal(MarkChange {
                photo: photo.clone(),
                attempt: Some(attempt.clone()),
            });
        }
        self.marks.insert(photo, uploads);
    }

    fn take_marks(&mut self, photo: &Path) -> Option<PhotoUploads> {
        let taken = self.marks.remove(photo)?;
        if taken.has_sends() {
            self.journal(MarkChange {
                photo: photo.to_owned(),
                attempt: None,
            });
        }
        Some(taken)
    }

    fn journal(&self, change: MarkChange) {
        if let Some(journal) = &self.marks_journal {
            journal.record(change);
        }
    }

    fn has_sends(&self, photo: &Path) -> bool {
        self.marks.get(photo).is_some_and(PhotoUploads::has_sends)
    }

    pub(crate) fn forget_temporary_file(&mut self, job: JobId) {
        if let Some(path) = self.temporary_files.remove(&job) {
            std::fs::remove_file(path).ok();
        }
    }

    pub(crate) fn save_the_copy_of_a_sent_file(&mut self, job: JobId) {
        if self.handed_to_the_queue.contains(&job) {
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
        self.unsaved_changes |= history_grew;
        // A server waited for reports again and again, and the queue file has nothing new to say.
        if saved_phase_of(phase) != saved_phase_of(phase_before) {
            self.unsaved_changes = true;
        }
        true
    }

    pub(crate) fn record_sent(&mut self, job: JobId) {
        let Some(recipe) = self.recipes.get(&job) else {
            return;
        };
        let record = SentRecord {
            destination: recipe.upload.destination_name.clone(),
            photo: recipe.upload.photo.clone(),
        };
        self.sent.retain(|earlier| *earlier != record);
        self.sent.push_back(record);
        while self.sent.len() > KEPT_SENT_RECORDS {
            self.sent.pop_front();
        }
        self.unsaved_changes = true;
    }

    pub(crate) fn keep_the_queue_in(&mut self, path: PathBuf) {
        self.queue_file = Some(path);
    }

    pub(crate) fn save_the_queue_if_changed(&mut self) {
        let Some(destination) = self.queue_file.clone().filter(|_| self.unsaved_changes) else {
            return;
        };
        let request = QueueToWrite {
            destination,
            file: self.to_queue_file(),
            failures: self.sink(),
        };
        self.unsaved_changes = false;
        self.queue_writer.write_the_latest(request);
    }

    pub(crate) fn save_the_queue_and_wait(&mut self) {
        self.queue_writer.wait_until_written();
        self.unsaved_changes |= self.queue_writer.latest_write_failed();
        self.save_the_queue_if_changed();
        self.queue_writer.wait_until_written();
    }

    fn to_queue_file(&self) -> QueueFile {
        let jobs = self
            .jobs
            .iter()
            .filter_map(|view| self.saved_job_of(view))
            .collect();
        QueueFile::new(jobs, self.sent.iter().cloned().collect())
    }

    fn saved_job_of(&self, view: &UploadJobView) -> Option<SavedJob> {
        let phase = saved_phase_of(view.phase)?;
        let recipe = self.recipes.get(&view.job)?;
        let upload = &recipe.upload;
        Some(SavedJob {
            photo: upload.photo.clone(),
            planned: save_planned_file(&upload.planned),
            destination_name: upload.destination_name.clone(),
            preset_id: upload.preset_id.clone(),
            destination: SavedDestination::of(&upload.job.destination)?,
            if_exists: upload.job.if_exists,
            log_folder: upload.log_folder.clone(),
            copy_folder: upload.copy_folder.clone(),
            local_path: upload.job.local_path.clone(),
            is_temporary: upload.temporary_file.is_some(),
            phase,
            failure: view.failure.clone().filter(|_| phase == SavedPhase::Failed),
            attempts: recipe.send_history.attempts,
            has_sent_bytes: recipe.send_history.has_sent_bytes,
        })
    }

    pub(crate) fn restore(&mut self, file: QueueFile, codes: &Arc<CodeReplacementSet>) {
        for saved in file.jobs {
            self.restore_job(saved, codes);
        }
        self.sent.extend(file.sent);
        while self.sent.len() > KEPT_SENT_RECORDS {
            self.sent.pop_front();
        }
        if !self.marks_came_from_a_file {
            let sent_photos: Vec<PathBuf> = self
                .sent
                .iter()
                .map(|record| record.photo.clone())
                .collect();
            for photo in sent_photos {
                if !self.has_sends(&photo) {
                    self.add_send(photo, attempt_without_details(KeptMark::Sent));
                }
            }
        }
    }

    fn restore_job(&mut self, saved: SavedJob, codes: &Arc<CodeReplacementSet>) {
        let planned = restore_planned_file(saved.planned, codes);
        let upload = QueuedUpload {
            photo: saved.photo,
            job: UploadJob {
                local_path: saved.local_path.clone(),
                destination: saved.destination.resolve(),
                remote_file_name: Some(planned.remote_file_name.clone()),
                if_exists: saved.if_exists,
            },
            planned,
            destination_name: saved.destination_name,
            preset_id: saved.preset_id,
            temporary_file: saved.is_temporary.then_some(saved.local_path),
            log_folder: saved.log_folder,
            copy_folder: saved.copy_folder,
        };
        let job_id = self.queue.reserve_job_id();
        let send_history = SendHistory {
            attempts: saved.attempts,
            has_sent_bytes: saved.has_sent_bytes,
        };
        match saved.phase {
            SavedPhase::Failed => {
                self.restore_as_failed(job_id, upload, saved.failure, send_history)
            }
            _ => self.resume(job_id, upload, send_history),
        }
    }

    fn restore_as_failed(
        &mut self,
        job_id: JobId,
        upload: QueuedUpload,
        failure: Option<String>,
        send_history: SendHistory,
    ) {
        self.clear_sending_mark(&upload.photo);
        if !self.has_sends(&upload.photo) {
            self.record_send(
                upload.photo.clone(),
                KeptMark::Failed,
                &upload.destination_name,
            );
        }
        self.queue.restore_failed(job_id, upload.job.clone());
        self.register(job_id, upload, UploadPhase::Failed, failure, send_history);
    }

    fn resume(&mut self, job_id: JobId, upload: QueuedUpload, send_history: SendHistory) {
        if !upload.planned.source.exists() {
            let failure = Some(SOURCE_MISSING.to_owned());
            self.restore_as_failed(job_id, upload, failure, send_history);
            return;
        }
        self.mark_sending(upload.photo.clone());
        match upload.needs_preparing() {
            false => {
                self.register(job_id, upload, UploadPhase::Queued, None, send_history);
                let job = self.recipes[&job_id].upload.job.clone();
                self.hand_to_the_queue(job_id, job);
            }
            true => {
                self.register(job_id, upload, UploadPhase::Preparing, None, send_history);
                self.prepare_again(job_id);
            }
        }
    }

    fn prepare_again(&mut self, job_id: JobId) {
        let request = self.recipes[&job_id].prepare_request(job_id);
        if let Err(reason) = self.prepare(request, SaveCheck::not_needed()) {
            self.fail_while_waiting(job_id, &reason);
        }
    }

    pub(crate) fn fail_while_waiting(&mut self, job_id: JobId, reason: &str) {
        self.preparing.remove(&job_id);
        let Some(recipe) = self.recipes.get(&job_id) else {
            return;
        };
        self.queue.restore_failed(job_id, recipe.upload.job.clone());
        self.show_job_as_failed(job_id, reason);
        self.unsaved_changes = true;
    }

    fn show_job_as_failed(&mut self, job: JobId, reason: &str) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Failed;
            view.failure = Some(reason.to_owned());
        }
    }
}

fn attempt_without_details(outcome: KeptMark) -> SendAttempt {
    SendAttempt {
        outcome,
        details: None,
    }
}

fn now_to_the_second() -> chrono::DateTime<chrono::Utc> {
    let now = chrono::Utc::now();
    chrono::DateTime::from_timestamp(now.timestamp(), 0).unwrap_or(now)
}

fn saved_phase_of(phase: UploadPhase) -> Option<SavedPhase> {
    match phase {
        UploadPhase::Preparing | UploadPhase::Queued => Some(SavedPhase::Queued),
        UploadPhase::Sending => Some(SavedPhase::Sending),
        // A phase of its own would make an older PhotoRig set the whole queue aside as unreadable.
        UploadPhase::Retrying(_) | UploadPhase::Waiting => Some(SavedPhase::Retrying),
        UploadPhase::Failed => Some(SavedPhase::Failed),
        UploadPhase::Succeeded | UploadPhase::Skipped | UploadPhase::Canceled => None,
    }
}

impl Drop for Uploads {
    fn drop(&mut self) {
        self.save_the_queue_and_wait();
        for cancel in self.preparing.values() {
            cancel.cancel();
        }
        self.prepare_pool.stop_and_wait();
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
    use crate::upload::queue_file;

    fn sent_record(number: usize) -> SentRecord {
        SentRecord {
            destination: "agency".into(),
            photo: PathBuf::from(format!("/photos/{number}.NEF")),
        }
    }

    fn no_codes() -> Arc<CodeReplacementSet> {
        Arc::new(CodeReplacementSet::empty(None))
    }

    #[test]
    fn only_the_last_ten_thousand_sent_photos_keep_their_mark() {
        let mut uploads = Uploads::new();
        let records = (0..KEPT_SENT_RECORDS + 5).map(sent_record).collect();

        uploads.restore(QueueFile::new(Vec::new(), records), &no_codes());

        assert_eq!(uploads.sent.len(), KEPT_SENT_RECORDS);
        assert_eq!(uploads.mark_of(Path::new("/photos/4.NEF")), None);
        assert_eq!(
            uploads.mark_of(Path::new("/photos/5.NEF")),
            Some(UploadMark::Sent)
        );
    }

    fn queued_render_of(photo: &str, destination_name: &str) -> QueuedUpload {
        let mut upload = queued_send_of(photo, destination_name);
        upload.planned.content = crate::send::Content::Rendered {
            spec: crate::send::RenderSpec {
                quality: 90,
                size_limit_bytes: None,
                crop: None,
                long_edge: None,
                convert_to_srgb: false,
                watermark: None,
                orientation: photorig_core::Orientation::Normal,
            },
            template: None,
        };
        upload
    }

    fn prepared_in(path: &Path, job: JobId, upload: &QueuedUpload) -> PreparedUpload {
        PreparedUpload {
            photo: upload.photo.clone(),
            target: UploadTarget {
                destination: upload.job.destination.clone(),
                destination_name: upload.destination_name.clone(),
                preset_id: None,
                if_exists: Default::default(),
                log_folder: None,
            },
            planned: upload.planned.clone(),
            local_path: path.to_owned(),
            is_temporary: true,
            copy_folder: None,
            job,
        }
    }

    #[test]
    fn a_file_to_render_shows_as_preparing_until_its_prepared_copy_arrives() {
        let folder = tempfile::tempdir().unwrap();
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        let upload = queued_render_of("/photos/1.NEF", "agency");

        let job = uploads.start_preparing(upload.clone()).unwrap();

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Preparing);
        assert!(uploads.is_preparing());
        assert_eq!(uploads.unfinished_count(), 1);
        let prepared_copy = folder.path().join("1.jpg");
        std::fs::write(&prepared_copy, b"jpeg").unwrap();

        uploads.enqueue_prepared(prepared_in(&prepared_copy, job, &upload));

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Queued);
        assert!(!uploads.is_preparing());
        assert_eq!(uploads.staged_file_count(), 1);
    }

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

    #[test]
    fn canceling_a_preparing_file_cancels_it_and_throws_away_a_copy_that_still_arrives() {
        let folder = tempfile::tempdir().unwrap();
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        let upload = queued_render_of("/photos/1.NEF", "agency");
        let job = uploads.start_preparing(upload.clone()).unwrap();

        assert!(matches!(
            uploads.cancel_preparing(job),
            Some(CanceledPreparation::OfFile)
        ));
        let late_copy = folder.path().join("1.jpg");
        std::fs::write(&late_copy, b"jpeg").unwrap();
        let enqueued = uploads.enqueue_prepared(prepared_in(&late_copy, job, &upload));

        assert_eq!(enqueued, None);
        assert!(!late_copy.exists());
        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Canceled);
        assert!(!uploads.is_preparing());
        assert_eq!(uploads.staged_file_count(), 0);
    }

    #[test]
    fn a_canceled_preparing_file_is_prepared_again_by_retry() {
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        let job = uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();
        uploads.cancel_preparing(job);

        uploads.retry(job, SaveCheck::not_needed(), &[]).unwrap();

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Preparing);
        let works = uploads.take_held_back_work();
        let [first, second] = works.as_slice() else {
            panic!("two works, not {}", works.len());
        };
        assert!(first.cancel().is_cancelled());
        assert!(!second.cancel().is_cancelled());
    }

    #[test]
    fn a_file_that_is_prepared_when_the_queue_is_saved_comes_back_as_queued_to_prepare() {
        let folder = tempfile::tempdir().unwrap();
        let queue_path = folder.path().join("queue.toml");
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        uploads.keep_the_queue_in(queue_path.clone());
        uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();

        uploads.save_the_queue_and_wait();

        let saved = queue_file::load(&queue_path).unwrap().unwrap();
        assert_eq!(saved.jobs.len(), 1);
        assert_eq!(saved.jobs[0].phase, SavedPhase::Queued);
    }

    fn queued_send_of(photo: &str, destination_name: &str) -> QueuedUpload {
        QueuedUpload::an_untouched_file(
            PathBuf::from(photo),
            UploadJob {
                local_path: PathBuf::from(photo),
                destination: photorig_transfer::ResolvedDestination {
                    protocol: photorig_transfer::Protocol::Ftp,
                    host: "127.0.0.1".into(),
                    port: 1,
                    username: "photographer".into(),
                    remote_directory: String::new(),
                    passive_mode: true,
                    credential: photorig_transfer::Credential::Keychain {
                        account: "agency-id".into(),
                    },
                    pinned_certificate: None,
                },
                remote_file_name: None,
                if_exists: Default::default(),
            },
            "1.NEF",
            destination_name,
        )
    }

    fn outcomes_newest_first(uploads: &Uploads, photo: &str) -> Vec<KeptMark> {
        (uploads.sends_newest_first(Path::new(photo)))
            .map(|attempt| attempt.outcome)
            .collect()
    }

    #[test]
    fn a_finished_job_records_when_and_where_it_went() {
        let mut uploads = Uploads::new();
        let before = now_to_the_second();
        let job = uploads.enqueue(queued_send_of("/photos/1.NEF", "TT Bild FTP"));

        uploads.record_the_send_of(job, KeptMark::Sent);

        let sends: Vec<&SendAttempt> = uploads
            .sends_newest_first(Path::new("/photos/1.NEF"))
            .collect();
        let [send] = sends.as_slice() else {
            panic!("one send, not {sends:?}");
        };
        let details = send.details.as_ref().expect("a real send has details");
        assert_eq!(details.destination.as_ref(), "TT Bild FTP");
        assert!(details.finished_at >= before && details.finished_at <= chrono::Utc::now());
    }

    #[test]
    fn every_send_of_a_photo_is_kept_newest_first_and_one_success_keeps_it_sent() {
        let mut uploads = Uploads::new();
        let first = uploads.enqueue(queued_send_of("/photos/1.NEF", "Club Dropbox"));
        let second = uploads.enqueue(queued_send_of("/photos/1.NEF", "TT Bild FTP"));

        uploads.record_the_send_of(first, KeptMark::Sent);
        uploads.record_the_send_of(second, KeptMark::Failed);

        assert_eq!(
            outcomes_newest_first(&uploads, "/photos/1.NEF"),
            [KeptMark::Failed, KeptMark::Sent]
        );
        assert_eq!(
            uploads.mark_of(Path::new("/photos/1.NEF")),
            Some(UploadMark::Sent)
        );
    }

    #[test]
    fn a_canceled_retry_of_a_failed_photo_leaves_it_failed() {
        let mut uploads = Uploads::new();
        let photo = PathBuf::from("/photos/1.NEF");
        uploads.record_send(photo.clone(), KeptMark::Failed, "agency");
        uploads.mark_sending(photo.clone());
        assert_eq!(uploads.mark_of(&photo), Some(UploadMark::Sending));

        uploads.clear_sending_mark(&photo);

        assert_eq!(uploads.mark_of(&photo), Some(UploadMark::Failed));
        assert_eq!(
            outcomes_newest_first(&uploads, "/photos/1.NEF"),
            [KeptMark::Failed]
        );
    }

    #[test]
    fn a_moved_photo_takes_every_send_along() {
        let mut uploads = Uploads::new();
        uploads.record_send(PathBuf::from("/a/1.NEF"), KeptMark::Sent, "Club Dropbox");
        uploads.record_send(PathBuf::from("/a/1.NEF"), KeptMark::Failed, "TT Bild FTP");

        uploads.carry_marks_along(&[MovedFile {
            from: PathBuf::from("/a/1.NEF"),
            to: PathBuf::from("/b/1.NEF"),
        }]);

        assert_eq!(outcomes_newest_first(&uploads, "/a/1.NEF"), []);
        assert_eq!(
            outcomes_newest_first(&uploads, "/b/1.NEF"),
            [KeptMark::Failed, KeptMark::Sent]
        );
    }

    #[test]
    fn sending_the_same_photo_twice_keeps_one_record() {
        let mut uploads = Uploads::new();
        uploads.restore(
            QueueFile::new(Vec::new(), vec![sent_record(1), sent_record(2)]),
            &no_codes(),
        );
        let job = uploads.enqueue(queued_send_of("/photos/1.NEF", "agency"));

        uploads.record_sent(job);

        let remembered: Vec<_> = uploads
            .sent
            .iter()
            .map(|record| record.photo.clone())
            .collect();
        assert_eq!(
            remembered,
            [
                PathBuf::from("/photos/2.NEF"),
                PathBuf::from("/photos/1.NEF")
            ]
        );
    }

    #[test]
    fn replacing_a_placeholder_in_place_bumps_the_jobs_revision() {
        let mut uploads = Uploads::new();
        let placeholder = uploads.queue.reserve_job_id();
        uploads.jobs.push(UploadJobView {
            job: placeholder,
            file_name: "first.jpg".into(),
            destination_name: "agency".into(),
            phase: UploadPhase::Preparing,
            bytes_sent: 0,
            bytes_total: 0,
            failure: None,
        });
        uploads
            .placeholders
            .insert(placeholder, PathBuf::from("/photos/first.jpg"));
        uploads.enqueue(queued_send_of("/photos/second.jpg", "agency"));
        let count_before = uploads.jobs().len();
        let newest_before = uploads.jobs().last().unwrap().job;
        let revision_before = uploads.jobs_revision();

        uploads.start_planned_files(
            placeholder,
            vec![queued_send_of("/photos/first.jpg", "agency")],
        );

        assert_eq!(uploads.jobs().len(), count_before);
        assert_eq!(uploads.jobs().last().unwrap().job, newest_before);
        assert_ne!(uploads.jobs_revision(), revision_before);
    }
}
