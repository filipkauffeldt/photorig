use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cull_meta::CodeReplacementSet;
use cull_transfer::{JobId, UploadEvent, UploadJob, UploadQueue};
use rune::Waker;

use crate::file_ops::MovedFile;
use crate::send::{PlannedFile, restore_planned_file, save_planned_file};
use crate::upload::marks_file::{KeptMark, MarkChange, MarksJournal, ReplayedMarks};
use crate::upload::queue_file::{
    self, KEPT_SENT_RECORDS, QueueFile, QueueFileError, SavedDestination, SavedJob, SavedPhase,
    SentRecord,
};
use crate::upload::work::{
    NoticeSink, PendingCopy, PrepareUpload, PreparedUpload, UploadTarget, WorkNotice,
    relay_queue_events, save_copy_in_background, start_prepare_worker,
};

const SOURCE_MISSING: &str = "source file missing";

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

#[derive(Clone)]
pub(crate) struct QueuedUpload {
    pub(crate) photo: PathBuf,
    pub(crate) job: UploadJob,
    pub(crate) planned: PlannedFile,
    pub(crate) destination_name: String,
    pub(crate) temporary_file: Option<PathBuf>,
    pub(crate) log_folder: Option<PathBuf>,
    pub(crate) copy_folder: Option<PathBuf>,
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
            content: crate::send::Content::Original,
            remote_file_name: remote_file_name.to_owned(),
        };
        Self {
            photo,
            job,
            planned,
            destination_name: destination_name.to_owned(),
            temporary_file: None,
            log_folder: None,
            copy_folder: None,
        }
    }
}

struct Recipe {
    upload: QueuedUpload,
    attempts: u32,
}

impl Recipe {
    fn needs_preparing(&self) -> bool {
        !self.upload.planned.is_sent_as_it_is() && !self.upload.job.local_path.exists()
    }

    fn prepare_request(&self, job: JobId) -> PrepareUpload {
        PrepareUpload {
            photo: self.upload.photo.clone(),
            planned: self.upload.planned.clone(),
            copy_folder: self.upload.copy_folder.clone(),
            target: UploadTarget {
                destination: self.upload.job.destination.clone(),
                destination_name: self.upload.destination_name.clone(),
                if_exists: self.upload.job.if_exists,
                log_folder: self.upload.log_folder.clone(),
            },
            reuse: Some(job),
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
    recipes: HashMap<JobId, Recipe>,
    temporary_files: HashMap<JobId, PathBuf>,
    pending_copies: HashMap<JobId, PendingCopy>,
    marks: HashMap<PathBuf, UploadMark>,
    marks_journal: Option<MarksJournal>,
    marks_came_from_a_file: bool,
    sent: VecDeque<SentRecord>,
    queue_file: Option<PathBuf>,
    unsaved_changes: bool,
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
            recipes: HashMap::new(),
            temporary_files: HashMap::new(),
            pending_copies: HashMap::new(),
            marks: HashMap::new(),
            marks_journal: None,
            marks_came_from_a_file: false,
            sent: VecDeque::new(),
            queue_file: None,
            unsaved_changes: false,
            waker: None,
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
        self.register(job_id, upload, UploadPhase::Queued, None, 0);
        self.queue.enqueue_with_id(job_id, job);
    }

    fn register(
        &mut self,
        job_id: JobId,
        upload: QueuedUpload,
        phase: UploadPhase,
        failure: Option<String>,
        attempts: u32,
    ) {
        self.remember_the_copy_to_save(job_id, &upload);
        match &upload.temporary_file {
            Some(path) => {
                self.temporary_files.insert(job_id, path.clone());
            }
            None => {
                self.temporary_files.remove(&job_id);
            }
        }
        self.show_in_the_list(job_id, &upload, phase, failure);
        self.recipes.insert(job_id, Recipe { upload, attempts });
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
            None => self.jobs.push(UploadJobView {
                job: job_id,
                file_name: upload.planned.remote_file_name.clone(),
                destination_name: upload.destination_name.clone(),
                phase,
                bytes_sent: 0,
                bytes_total: 0,
                failure,
            }),
        }
    }

    pub(crate) fn enqueue_prepared(&mut self, prepared: PreparedUpload) -> JobId {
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
            temporary_file: prepared.is_temporary.then_some(prepared.local_path),
            log_folder: prepared.target.log_folder,
            copy_folder: prepared.copy_folder,
        };
        match prepared.reuse {
            Some(job_id) => {
                let attempts = self.attempts_of(job_id);
                self.register(job_id, upload.clone(), UploadPhase::Queued, None, attempts);
                self.queue.enqueue_with_id(job_id, upload.job);
                job_id
            }
            None => self.enqueue(upload),
        }
    }

    fn attempts_of(&self, job: JobId) -> u32 {
        self.recipes.get(&job).map_or(0, |recipe| recipe.attempts)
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

    pub(crate) fn retry(&mut self, job: JobId) -> Result<(), String> {
        let request = self
            .recipes
            .get(&job)
            .filter(|recipe| recipe.needs_preparing())
            .map(|recipe| recipe.prepare_request(job));
        let Some(request) = request else {
            self.queue.retry(job);
            return Ok(());
        };
        self.prepare(request)?;
        self.show_job_as_waiting(job);
        Ok(())
    }

    fn show_job_as_waiting(&mut self, job: JobId) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Queued;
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

    pub(crate) fn mark_of(&self, photo: &Path) -> Option<UploadMark> {
        self.marks.get(photo).copied()
    }

    pub(crate) fn photo_of(&self, job: JobId) -> Option<PathBuf> {
        self.recipes
            .get(&job)
            .map(|recipe| recipe.upload.photo.clone())
    }

    #[cfg(test)]
    pub(crate) fn staged_file_count(&self) -> usize {
        self.temporary_files.len()
    }

    pub(crate) fn clear_sending_mark(&mut self, photo: &Path) {
        if self.marks.get(photo) == Some(&UploadMark::Sending) {
            self.take_mark(photo);
        }
    }

    pub(crate) fn set_mark(&mut self, photo: PathBuf, mark: UploadMark) {
        if self.marks.get(&photo) != Some(&UploadMark::Sent) {
            self.put_mark(photo, mark);
        }
    }

    pub(crate) fn keep_marks_in(&mut self, journal: MarksJournal, saved: Option<ReplayedMarks>) {
        if let Some(saved) = saved {
            self.marks_came_from_a_file = true;
            for (photo, mark) in &saved.oldest_first {
                self.marks.insert(photo.clone(), upload_mark_of(*mark));
            }
            if saved.needs_compacting {
                journal.rewrite(saved.oldest_first);
            }
        }
        self.marks_journal = Some(journal);
    }

    pub(crate) fn carry_marks_along(&mut self, moves: &[MovedFile]) {
        for moved in moves {
            if let Some(mark) = self.take_mark(&moved.from) {
                self.put_mark(moved.to.clone(), mark);
            }
        }
    }

    pub(crate) fn forget_marks_of_photos_gone_from(
        &mut self,
        folder: &Path,
        is_listed: impl Fn(&Path) -> bool,
    ) {
        let gone: Vec<PathBuf> = (self.marks.iter())
            .filter(|(photo, mark)| {
                kept_mark_of(**mark).is_some() && photo.parent() == Some(folder)
            })
            .map(|(photo, _)| photo)
            .filter(|photo| !is_listed(photo) && !photo.exists())
            .cloned()
            .collect();
        for photo in gone {
            self.take_mark(&photo);
        }
    }

    fn put_mark(&mut self, photo: PathBuf, mark: UploadMark) {
        let before = self.marks.insert(photo.clone(), mark);
        self.journal_if_kept_mark_changed(photo, before, Some(mark));
    }

    fn take_mark(&mut self, photo: &Path) -> Option<UploadMark> {
        let before = self.marks.remove(photo);
        self.journal_if_kept_mark_changed(photo.to_owned(), before, None);
        before
    }

    fn journal_if_kept_mark_changed(
        &self,
        photo: PathBuf,
        before: Option<UploadMark>,
        after: Option<UploadMark>,
    ) {
        let kept_after = after.and_then(kept_mark_of);
        if before.and_then(kept_mark_of) == kept_after {
            return;
        }
        if let Some(journal) = &self.marks_journal {
            journal.record(MarkChange {
                photo,
                mark: kept_after,
            });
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
        self.recipes
            .get(&job)
            .and_then(|recipe| recipe.upload.log_folder.as_deref())
    }

    pub(crate) fn view_of(&self, job: JobId) -> Option<&UploadJobView> {
        self.jobs.iter().find(|view| view.job == job)
    }

    pub(crate) fn apply(&mut self, event: &UploadEvent) -> bool {
        let job = event_job(event);
        let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) else {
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
        if changes_what_is_saved(event) {
            self.unsaved_changes = true;
        }
        if counts_as_an_attempt(event)
            && let Some(recipe) = self.recipes.get_mut(&job)
        {
            recipe.attempts = recipe.attempts.saturating_add(1);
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

    pub(crate) fn save_the_queue_if_changed(&mut self) -> Result<(), QueueFileError> {
        let Some(path) = self.queue_file.clone().filter(|_| self.unsaved_changes) else {
            return Ok(());
        };
        self.unsaved_changes = false;
        queue_file::save(&path, &self.to_queue_file())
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
            destination: SavedDestination::of(&upload.job.destination)?,
            if_exists: upload.job.if_exists,
            log_folder: upload.log_folder.clone(),
            copy_folder: upload.copy_folder.clone(),
            local_path: upload.job.local_path.clone(),
            is_temporary: upload.temporary_file.is_some(),
            phase,
            failure: view.failure.clone().filter(|_| phase == SavedPhase::Failed),
            attempts: recipe.attempts,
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
                self.put_mark(photo, UploadMark::Sent);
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
            temporary_file: saved.is_temporary.then_some(saved.local_path),
            log_folder: saved.log_folder,
            copy_folder: saved.copy_folder,
        };
        let job_id = self.queue.reserve_job_id();
        match saved.phase {
            SavedPhase::Failed => {
                self.restore_as_failed(job_id, upload, saved.failure, saved.attempts)
            }
            _ => self.resume(job_id, upload, saved.attempts),
        }
    }

    fn restore_as_failed(
        &mut self,
        job_id: JobId,
        upload: QueuedUpload,
        failure: Option<String>,
        attempts: u32,
    ) {
        self.put_mark(upload.photo.clone(), UploadMark::Failed);
        self.queue.restore_failed(job_id, upload.job.clone());
        self.register(job_id, upload, UploadPhase::Failed, failure, attempts);
    }

    fn resume(&mut self, job_id: JobId, upload: QueuedUpload, attempts: u32) {
        if !upload.planned.source.exists() {
            let failure = Some(SOURCE_MISSING.to_owned());
            self.restore_as_failed(job_id, upload, failure, attempts);
            return;
        }
        self.set_mark(upload.photo.clone(), UploadMark::Sending);
        self.register(job_id, upload, UploadPhase::Queued, None, attempts);
        let recipe = &self.recipes[&job_id];
        match recipe.needs_preparing() {
            false => self
                .queue
                .enqueue_with_id(job_id, recipe.upload.job.clone()),
            true => self.prepare_again(job_id),
        }
    }

    fn prepare_again(&mut self, job_id: JobId) {
        let request = self.recipes[&job_id].prepare_request(job_id);
        if let Err(reason) = self.prepare(request) {
            self.fail_while_waiting(job_id, &reason);
        }
    }

    pub(crate) fn fail_while_waiting(&mut self, job_id: JobId, reason: &str) {
        let Some(recipe) = self.recipes.get(&job_id) else {
            return;
        };
        self.queue.restore_failed(job_id, recipe.upload.job.clone());
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job_id) {
            view.phase = UploadPhase::Failed;
            view.failure = Some(reason.to_owned());
        }
        self.unsaved_changes = true;
    }
}

fn kept_mark_of(mark: UploadMark) -> Option<KeptMark> {
    match mark {
        UploadMark::Sent => Some(KeptMark::Sent),
        UploadMark::Failed => Some(KeptMark::Failed),
        UploadMark::Sending => None,
    }
}

fn upload_mark_of(mark: KeptMark) -> UploadMark {
    match mark {
        KeptMark::Sent => UploadMark::Sent,
        KeptMark::Failed => UploadMark::Failed,
    }
}

fn saved_phase_of(phase: UploadPhase) -> Option<SavedPhase> {
    match phase {
        UploadPhase::Queued => Some(SavedPhase::Queued),
        UploadPhase::Sending => Some(SavedPhase::Sending),
        UploadPhase::Retrying(_) => Some(SavedPhase::Retrying),
        UploadPhase::Failed => Some(SavedPhase::Failed),
        UploadPhase::Succeeded | UploadPhase::Skipped | UploadPhase::Canceled => None,
    }
}

fn changes_what_is_saved(event: &UploadEvent) -> bool {
    !matches!(event, UploadEvent::Progress { .. })
}

fn counts_as_an_attempt(event: &UploadEvent) -> bool {
    matches!(
        event,
        UploadEvent::Started { .. } | UploadEvent::Retrying { .. }
    )
}

impl Drop for Uploads {
    fn drop(&mut self) {
        if let Err(failure) = self.save_the_queue_if_changed() {
            eprintln!("upload queue: {failure}");
        }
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn sending_the_same_photo_twice_keeps_one_record() {
        let mut uploads = Uploads::new();
        uploads.restore(
            QueueFile::new(Vec::new(), vec![sent_record(1), sent_record(2)]),
            &no_codes(),
        );
        let job = uploads.enqueue(QueuedUpload::an_untouched_file(
            PathBuf::from("/photos/1.NEF"),
            UploadJob {
                local_path: PathBuf::from("/photos/1.NEF"),
                destination: cull_transfer::ResolvedDestination {
                    protocol: cull_transfer::Protocol::Ftp,
                    host: "127.0.0.1".into(),
                    port: 1,
                    username: "photographer".into(),
                    remote_directory: String::new(),
                    passive_mode: true,
                    credential: cull_transfer::Credential::Keychain {
                        account: "agency-id".into(),
                    },
                    pinned_certificate: None,
                },
                remote_file_name: None,
                if_exists: Default::default(),
            },
            "1.NEF",
            "agency",
        ));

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
}
