use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, Metadata};
use std::io::{Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::commit::{
    Unsettled, move_part_file_into_place, settle_earlier_attempt, settle_old_file_moved_aside,
};
use crate::fingerprint::SourceFingerprint;
use crate::job::{JobId, UploadEvent, UploadJob};
use crate::known_hosts::TrustedHostKeys;
use crate::placement::{Placement, choose_placement, placement_named};
use crate::server_wait::{
    CANCEL_POLL_INTERVAL, DestinationWatch, NamedHosts, ServerWait, Timeouts,
};
use crate::source_hold::{SourceNow, Sources};
use crate::transport::{Transport, connect_transport};
use crate::withdrawal::Claims;
use crate::{Result, TransferError};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);
// Short, so that uploads carry on soon after the network is back.
const MAX_SERVER_WAIT_DELAY: Duration = Duration::from_secs(30);
const COMPLETION_POLL_INTERVAL: Duration = Duration::from_millis(50);
// No byte moved and no reply for this long means the link is gone; a Wi-Fi roam or a busy server
// recovers well within it.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
// After the last byte the server may still be draining buffered data, scanning or moving the file.
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
pub struct QueueOptions {
    pub parallel_uploads_per_destination: usize,
    /// Connections that may break after login without the server getting further into the file.
    /// A server that cannot be reached is waited for and never counts.
    pub max_attempts: u32,
    pub first_retry_delay: Duration,
    pub connect_timeout: Duration,
    /// Longest wait without a byte moving or a reply. Never limits how long a whole upload takes.
    pub idle_timeout: Duration,
    /// Longest wait for the server to confirm a file after its last byte was sent.
    pub completion_timeout: Duration,
    /// Without them no SFTP connection is made.
    pub trusted_host_keys: Option<TrustedHostKeys>,
}

impl Default for QueueOptions {
    fn default() -> Self {
        Self {
            parallel_uploads_per_destination: 2,
            max_attempts: 5,
            first_retry_delay: Duration::from_secs(1),
            connect_timeout: Duration::from_secs(30),
            idle_timeout: IDLE_TIMEOUT,
            completion_timeout: COMPLETION_TIMEOUT,
            trusted_host_keys: None,
        }
    }
}

#[derive(Clone)]
pub struct UploadQueue {
    commands: Sender<Command>,
    next_job_id: Arc<AtomicU64>,
    dispatcher_thread: Arc<Mutex<Option<JoinHandle<()>>>>,
    named_hosts: NamedHosts,
    sources: Sources,
    claims: Claims,
}

enum Command {
    Enqueue(JobId, UploadJob),
    RestoreFailed(JobId, UploadJob),
    Cancel(JobId),
    Retry(JobId),
    Shutdown,
}

struct Completion(JobId, UploadOutcome);

enum UploadOutcome {
    Succeeded,
    Skipped,
    Failed,
    Canceled,
    // Ended without a word, to make way for the job handed in for the same id.
    Superseded,
}

enum Delivery {
    Sent { remote_file_name: String },
    Skipped,
}

enum Attempted {
    Delivered(Delivery),
    // Written to in place while it was being sent, so what the server got may mix old and new.
    SourceChanged,
}

type Upload = fn(
    JobId,
    &UploadJob,
    &str,
    &QueueOptions,
    &Sender<UploadEvent>,
    &JobSignals,
) -> Result<Delivery>;

// What every worker thread is started with.
#[derive(Clone)]
struct Uploading {
    options: QueueOptions,
    upload: Upload,
}

impl UploadQueue {
    pub fn start(events: Sender<UploadEvent>) -> Self {
        Self::start_with(events, QueueOptions::default())
    }

    pub fn start_with(events: Sender<UploadEvent>, options: QueueOptions) -> Self {
        let upload = upload_with_retries;
        Self::start_uploading_with(events, Uploading { options, upload })
    }

    fn start_uploading_with(events: Sender<UploadEvent>, uploading: Uploading) -> Self {
        let (commands, command_receiver) = mpsc::channel();
        let (completions, completion_receiver) = mpsc::channel::<Completion>();
        let named_hosts = NamedHosts::default();
        let sources = Sources::default();
        let claims = Claims::default();
        let dispatcher = Dispatcher {
            uploading,
            entries: HashMap::new(),
            pending: VecDeque::new(),
            running_counts: HashMap::new(),
            running_remote_targets: HashSet::new(),
            running_jobs: HashMap::new(),
            worker_threads: Vec::new(),
            events,
            completions,
            named_hosts: named_hosts.clone(),
            sources: sources.clone(),
            claims: claims.clone(),
        };
        let dispatcher_thread = std::thread::Builder::new()
            .name("upload-queue".into())
            .spawn(move || dispatch_commands(command_receiver, completion_receiver, dispatcher))
            .expect("the upload queue can spawn its dispatcher thread");
        Self {
            commands,
            next_job_id: Arc::new(AtomicU64::new(0)),
            dispatcher_thread: Arc::new(Mutex::new(Some(dispatcher_thread))),
            named_hosts,
            sources,
            claims,
        }
    }

    pub fn enqueue(&self, job: UploadJob) -> JobId {
        let job_id = self.reserve_job_id();
        self.enqueue_with_id(job_id, job);
        job_id
    }

    pub fn reserve_job_id(&self) -> JobId {
        JobId(self.next_job_id.fetch_add(1, Ordering::Relaxed))
    }

    /// A job still running under this id is followed by this one. If it is only waiting, it ends
    /// at once without an event.
    pub fn enqueue_with_id(&self, job_id: JobId, job: UploadJob) {
        self.sources
            .follow_the_job_handed_in(job_id, &job.local_path);
        let _ = self.commands.send(Command::Enqueue(job_id, job));
    }

    pub fn restore_failed(&self, job_id: JobId, job: UploadJob) {
        let _ = self.commands.send(Command::RestoreFailed(job_id, job));
    }

    pub fn cancel(&self, job_id: JobId) {
        let _ = self.commands.send(Command::Cancel(job_id));
    }

    /// Cancels job `job_id` only if it is not sending and nothing of it can be on the server under
    /// its final name. When this says `true`, neither will happen from now on.
    pub fn withdraw_if_nothing_has_arrived(&self, job_id: JobId) -> bool {
        let withdrawn = self.claims.withdraw(job_id);
        if withdrawn {
            self.cancel(job_id);
        }
        withdrawn
    }

    pub fn retry(&self, job_id: JobId) {
        let _ = self.commands.send(Command::Retry(job_id));
    }

    /// The destination job `job_id` was made from now names `host`. If the job's server is another
    /// one, it does not sign in there again and fails; a transfer already signed in may finish.
    /// Call this before storing a changed password.
    pub fn destination_names_host(&self, job_id: JobId, destination_name: &str, host: &str) {
        let named = (destination_name.to_owned(), host.to_owned());
        let mut named_hosts = (self.named_hosts.lock()).unwrap_or_else(PoisonError::into_inner);
        named_hosts.insert(job_id, named);
    }

    /// Once this returns, job `job_id` does not open its file until `release_source`, so the file
    /// can be moved; what it has open already it sends on. Never waits for the job.
    pub fn hold_source(&self, job_id: JobId) {
        self.sources.hold(job_id);
    }

    pub fn release_source(&self, job_id: JobId, now: SourceNow) {
        self.sources.release(job_id, now);
    }

    pub fn shutdown(self) {
        let _ = self.commands.send(Command::Shutdown);
        let dispatcher_thread = self
            .dispatcher_thread
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(dispatcher_thread) = dispatcher_thread {
            let _ = dispatcher_thread.join();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobState {
    Pending,
    Running,
    Succeeded,
    Skipped,
    Failed,
    Canceled,
}

struct JobEntry {
    job: UploadJob,
    file_name: String,
    destination_key: String,
    remote_target_key: String,
    state: JobState,
}

struct Dispatcher {
    uploading: Uploading,
    entries: HashMap<JobId, JobEntry>,
    pending: VecDeque<JobId>,
    running_counts: HashMap<String, usize>,
    running_remote_targets: HashSet<String>,
    running_jobs: HashMap<JobId, RunningJob>,
    worker_threads: Vec<JoinHandle<()>>,
    events: Sender<UploadEvent>,
    completions: Sender<Completion>,
    named_hosts: NamedHosts,
    sources: Sources,
    claims: Claims,
}

#[derive(Clone, Default)]
struct JobSignals {
    cancel: Arc<AtomicBool>,
    try_now: Arc<AtomicBool>,
    superseded: Arc<AtomicBool>,
    // Held while a worker reports its end, so that a successor's events only come after.
    ending: Arc<Mutex<()>>,
    destination: DestinationWatch,
    sources: Sources,
    claims: Claims,
}

struct RunningJob {
    signals: JobSignals,
    successor: Option<Successor>,
}

// Handed in while the worker for the same id was still running.
enum Successor {
    Send(UploadJob),
    KeepAsFailed(UploadJob),
    KeepAsCanceled(UploadJob),
}

impl Successor {
    fn into_job(self) -> UploadJob {
        match self {
            Self::Send(job) | Self::KeepAsFailed(job) | Self::KeepAsCanceled(job) => job,
        }
    }
}

impl RunningJob {
    fn make_way_for(&mut self, successor: Successor) {
        self.signals.superseded.store(true, Ordering::Relaxed);
        self.signals.try_now.store(true, Ordering::Relaxed);
        self.successor = Some(successor);
    }

    fn cancel(&mut self) {
        self.signals.cancel.store(true, Ordering::Relaxed);
        self.successor = self
            .successor
            .take()
            .map(|successor| Successor::KeepAsCanceled(successor.into_job()));
    }

    fn retry(&mut self, running_job: &UploadJob) {
        let canceled = self.signals.cancel.load(Ordering::Relaxed);
        match self.successor.take() {
            Some(successor) => self.make_way_for(Successor::Send(successor.into_job())),
            None if canceled => self.make_way_for(Successor::Send(running_job.clone())),
            None => self.signals.try_now.store(true, Ordering::Relaxed),
        }
    }
}

fn dispatch_commands(
    commands: Receiver<Command>,
    completions: Receiver<Completion>,
    mut dispatcher: Dispatcher,
) {
    loop {
        let received = commands.recv_timeout(COMPLETION_POLL_INTERVAL);
        while let Ok(Completion(job_id, outcome)) = completions.try_recv() {
            dispatcher.worker_finished(job_id, outcome);
        }
        match received {
            Ok(Command::Enqueue(job_id, job)) => dispatcher.enqueue(job_id, job),
            Ok(Command::RestoreFailed(job_id, job)) => dispatcher.restore_failed(job_id, job),
            Ok(Command::Cancel(job_id)) => dispatcher.cancel(job_id),
            Ok(Command::Retry(job_id)) => dispatcher.retry(job_id),
            Ok(Command::Shutdown) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        dispatcher.start_ready_jobs();
    }
    dispatcher.wind_down();
}

impl Dispatcher {
    fn enqueue(&mut self, job_id: JobId, job: UploadJob) {
        if let Some(running) = self.running_jobs.get_mut(&job_id) {
            running.make_way_for(Successor::Send(job));
            return;
        }
        self.list_as_pending(job_id, job);
        self.pending.push_back(job_id);
    }

    fn list_as_pending(&mut self, job_id: JobId, job: UploadJob) {
        let entry = entry_for(job, JobState::Pending);
        let _ = self.events.send(UploadEvent::Queued {
            job: job_id,
            file_name: entry.file_name.clone(),
        });
        self.pending.retain(|pending| *pending != job_id);
        self.entries.insert(job_id, entry);
    }

    fn restore_failed(&mut self, job_id: JobId, job: UploadJob) {
        if let Some(running) = self.running_jobs.get_mut(&job_id) {
            running.make_way_for(Successor::KeepAsFailed(job));
            return;
        }
        self.pending.retain(|pending| *pending != job_id);
        self.entries
            .insert(job_id, entry_for(job, JobState::Failed));
    }

    fn cancel(&mut self, job_id: JobId) {
        if let Some(running) = self.running_jobs.get_mut(&job_id) {
            running.cancel();
            return;
        }
        let pending_position = match self.pending.iter().position(|pending| *pending == job_id) {
            Some(position) => position,
            None => return,
        };
        self.pending.remove(pending_position);
        let entry = match self.entries.get_mut(&job_id) {
            Some(entry) => entry,
            None => return,
        };
        entry.state = JobState::Canceled;
        let _ = self.events.send(UploadEvent::Canceled {
            job: job_id,
            file_name: entry.file_name.clone(),
        });
    }

    fn retry(&mut self, job_id: JobId) {
        if let Some(running) = self.running_jobs.get_mut(&job_id) {
            if let Some(entry) = self.entries.get(&job_id) {
                running.retry(&entry.job);
            }
            return;
        }
        let entry = match self.entries.get_mut(&job_id) {
            Some(entry) => entry,
            None => return,
        };
        match entry.state {
            JobState::Failed | JobState::Canceled => {
                entry.state = JobState::Pending;
                let _ = self.events.send(UploadEvent::Queued {
                    job: job_id,
                    file_name: entry.file_name.clone(),
                });
            }
            _ => return,
        }
        self.pending.push_back(job_id);
    }

    fn worker_finished(&mut self, job_id: JobId, outcome: UploadOutcome) {
        let running = self.running_jobs.remove(&job_id);
        let entry = match self.entries.get_mut(&job_id) {
            Some(entry) => entry,
            None => return,
        };
        entry.state = match outcome {
            UploadOutcome::Succeeded => JobState::Succeeded,
            UploadOutcome::Skipped => JobState::Skipped,
            UploadOutcome::Failed => JobState::Failed,
            UploadOutcome::Canceled | UploadOutcome::Superseded => JobState::Canceled,
        };
        if let Some(running) = self.running_counts.get_mut(&entry.destination_key) {
            *running = running.saturating_sub(1);
        }
        self.running_remote_targets.remove(&entry.remote_target_key);
        if let Some(running) = running {
            self.follow_up(job_id, outcome, running);
        }
    }

    fn follow_up(&mut self, job_id: JobId, outcome: UploadOutcome, running: RunningJob) {
        drop(running.signals.ending.lock());
        let canceled_after_it_had_made_way = matches!(outcome, UploadOutcome::Superseded)
            && running.signals.cancel.load(Ordering::Relaxed);
        if canceled_after_it_had_made_way && let Some(entry) = self.entries.get(&job_id) {
            let _ = self.events.send(UploadEvent::Canceled {
                job: job_id,
                file_name: entry.file_name.clone(),
            });
        }
        match running.successor {
            Some(Successor::Send(job)) => {
                self.list_as_pending(job_id, job);
                self.pending.push_front(job_id);
            }
            Some(Successor::KeepAsFailed(job)) => self.restore_failed(job_id, job),
            Some(Successor::KeepAsCanceled(job)) => {
                self.entries
                    .insert(job_id, entry_for(job, JobState::Canceled));
            }
            None => {}
        }
    }

    fn start_ready_jobs(&mut self) {
        let mut index = 0;
        while index < self.pending.len() {
            let job_id = self.pending[index];
            if self.can_start(job_id) {
                self.pending.remove(index);
                self.spawn_worker(job_id);
            } else {
                index += 1;
            }
        }
    }

    fn can_start(&self, job_id: JobId) -> bool {
        let entry = self
            .entries
            .get(&job_id)
            .expect("a pending job has an entry");
        let running = self
            .running_counts
            .get(&entry.destination_key)
            .copied()
            .unwrap_or(0);
        let under_parallel_limit =
            running < self.uploading.options.parallel_uploads_per_destination;
        let remote_name_is_free = !self
            .running_remote_targets
            .contains(&entry.remote_target_key);
        under_parallel_limit && remote_name_is_free && !self.sources.is_held(job_id)
    }

    fn spawn_worker(&mut self, job_id: JobId) {
        let entry = self
            .entries
            .get_mut(&job_id)
            .expect("a dispatched job has an entry");
        entry.state = JobState::Running;
        let job = entry.job.clone();
        let file_name = entry.file_name.clone();
        let destination_key = entry.destination_key.clone();
        let remote_target_key = entry.remote_target_key.clone();
        let signals = JobSignals {
            destination: DestinationWatch {
                named_hosts: self.named_hosts.clone(),
                job_id: Some(job_id),
                job_host: job.destination.host.clone(),
            },
            sources: self.sources.clone(),
            claims: self.claims.clone(),
            ..JobSignals::default()
        };
        let running = RunningJob {
            signals: signals.clone(),
            successor: None,
        };
        self.running_jobs.insert(job_id, running);
        *self.running_counts.entry(destination_key).or_insert(0) += 1;
        self.running_remote_targets.insert(remote_target_key);
        let events = self.events.clone();
        let uploading = self.uploading.clone();
        let completions = self.completions.clone();
        let worker_thread = std::thread::Builder::new()
            .name("upload-worker".into())
            .spawn(move || {
                run_upload(
                    job_id,
                    job,
                    file_name,
                    uploading,
                    events,
                    completions,
                    signals,
                )
            })
            .expect("the upload queue can spawn worker threads");
        self.worker_threads.push(worker_thread);
    }

    fn wind_down(mut self) {
        self.pending.clear();
        for entry in self.entries.values_mut() {
            if entry.state == JobState::Pending {
                entry.state = JobState::Canceled;
            }
        }
        for running in self.running_jobs.values() {
            running.signals.cancel.store(true, Ordering::Relaxed);
        }
        for worker_thread in self.worker_threads.drain(..) {
            let _ = worker_thread.join();
        }
    }
}

fn entry_for(job: UploadJob, state: JobState) -> JobEntry {
    let file_name = job
        .local_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| job.local_path.display().to_string());
    let destination_key = job.destination.connection_key();
    let remote_target_key = remote_target_key_of(&job, &file_name);
    JobEntry {
        job,
        file_name,
        destination_key,
        remote_target_key,
        state,
    }
}

fn remote_target_key_of(job: &UploadJob, local_file_name: &str) -> String {
    let wanted_file_name = job.remote_file_name.as_deref().unwrap_or(local_file_name);
    format!(
        "{}|{}|{}",
        job.destination.connection_key(),
        job.destination.remote_directory.trim_end_matches('/'),
        wanted_file_name
    )
}

fn run_upload(
    job_id: JobId,
    job: UploadJob,
    file_name: String,
    uploading: Uploading,
    events: Sender<UploadEvent>,
    completions: Sender<Completion>,
    signals: JobSignals,
) {
    let _ = events.send(UploadEvent::Started {
        job: job_id,
        file_name: file_name.clone(),
    });
    // A panic costs this job only. The dispatcher still hears of its end and frees its slot.
    let delivery = catch_unwind(AssertUnwindSafe(|| {
        let options = &uploading.options;
        (uploading.upload)(job_id, &job, &file_name, options, &events, &signals)
    }))
    .unwrap_or(Err(TransferError::StoppedUnexpectedly));
    let names_a_file_left_on_the_server = matches!(
        delivery,
        Err(TransferError::OldFileLeftBehind { .. } | TransferError::OldFileNotRemoved { .. })
    );
    let (outcome, terminal_event) = match delivery {
        Ok(Delivery::Sent { remote_file_name }) => (
            UploadOutcome::Succeeded,
            UploadEvent::Succeeded {
                job: job_id,
                file_name,
                remote_file_name,
            },
        ),
        Ok(Delivery::Skipped) => (
            UploadOutcome::Skipped,
            UploadEvent::Skipped {
                job: job_id,
                file_name,
            },
        ),
        Err(TransferError::Canceled) => (
            UploadOutcome::Canceled,
            UploadEvent::Canceled {
                job: job_id,
                file_name,
            },
        ),
        Err(failure) => (
            UploadOutcome::Failed,
            UploadEvent::Failed {
                job: job_id,
                file_name,
                reason: failure.to_string(),
                trust_problem: failure.trust_problem(),
            },
        ),
    };
    let _ending = signals
        .ending
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let makes_way = signals.superseded.load(Ordering::Relaxed)
        && !signals.cancel.load(Ordering::Relaxed)
        && !names_a_file_left_on_the_server
        && matches!(outcome, UploadOutcome::Failed | UploadOutcome::Canceled);
    if makes_way {
        let _ = completions.send(Completion(job_id, UploadOutcome::Superseded));
        return;
    }
    // The dispatcher must know the job is over before anyone can answer the event with a retry.
    let _ = completions.send(Completion(job_id, outcome));
    let _ = events.send(terminal_event);
}

fn upload_with_retries(
    job_id: JobId,
    job: &UploadJob,
    file_name: &str,
    options: &QueueOptions,
    events: &Sender<UploadEvent>,
    signals: &JobSignals,
) -> Result<Delivery> {
    let wanted_file_name = remote_file_name_of(&job.local_path, job.remote_file_name.as_deref())?;
    reject_control_characters(&wanted_file_name)?;
    reject_control_characters(&job.destination.remote_directory)?;
    let mut progress = ProgressReporter {
        job_id,
        events: events.clone(),
        last_report: None,
    };
    let attempt_input = AttemptInput {
        job_id,
        sources: &signals.sources,
        job,
        wanted_file_name: &wanted_file_name,
        cancel_flag: &signals.cancel,
        superseded: &signals.superseded,
        destination: &signals.destination,
        claims: &signals.claims,
        options,
    };
    let mut unsettled = Unsettled::default();
    let mut drops = DropRecord::default();
    let mut unreached_in_a_row: u32 = 0;
    let delivery = loop {
        if signals.cancel.load(Ordering::Relaxed) {
            break Err(TransferError::Canceled);
        }
        let mut trace = AttemptTrace::default();
        let attempted = attempt_upload(
            &attempt_input,
            &mut trace,
            &mut progress,
            &mut unsettled,
            &mut drops,
        );
        signals.claims.stop_sending(job_id);
        let failure = match attempted {
            Ok(Attempted::Delivered(delivery)) => break Ok(delivery),
            Ok(Attempted::SourceChanged) => continue,
            Err(failure) => failure,
        };
        if must_make_way(signals, &unsettled) {
            break Err(TransferError::Canceled);
        }
        let logged_in = trace.logged_in.load(Ordering::Relaxed);
        if logged_in {
            unreached_in_a_row = 0;
        }
        let drop_count = drops.since_progress.saturating_add(1);
        let step = next_step(
            &failure,
            logged_in,
            drop_count,
            trace.sent_bytes,
            options.max_attempts,
        );
        let delay = match step {
            NextStep::GiveUp => break Err(failure),
            NextStep::WaitForServer => {
                unreached_in_a_row = unreached_in_a_row.saturating_add(1);
                let _ = events.send(UploadEvent::Waiting {
                    job: job_id,
                    file_name: file_name.into(),
                    reason: failure.to_string(),
                });
                retry_delay(options.first_retry_delay, unreached_in_a_row)
                    .min(MAX_SERVER_WAIT_DELAY)
            }
            NextStep::TryAgain => {
                let delay = retry_delay(options.first_retry_delay, drop_count);
                let _ = events.send(UploadEvent::Retrying {
                    job: job_id,
                    file_name: file_name.into(),
                    attempt: drop_count.saturating_add(1).min(options.max_attempts),
                    delay,
                });
                drops.add(failure);
                delay
            }
        };
        if let Err(canceled) = wait_before_next_attempt(delay, signals, &unsettled) {
            break Err(canceled);
        }
    };
    delivery.map_err(|failure| unsettled.explain(failure))
}

struct AttemptInput<'a> {
    job_id: JobId,
    sources: &'a Sources,
    job: &'a UploadJob,
    wanted_file_name: &'a str,
    cancel_flag: &'a Arc<AtomicBool>,
    superseded: &'a Arc<AtomicBool>,
    destination: &'a DestinationWatch,
    claims: &'a Claims,
    options: &'a QueueOptions,
}

impl AttemptInput<'_> {
    fn server_wait(&self) -> ServerWait {
        let timeouts = Timeouts {
            connect: self.options.connect_timeout,
            idle: self.options.idle_timeout,
            completion: self.options.completion_timeout,
        };
        ServerWait::new(
            &self.job.destination.host,
            timeouts,
            self.cancel_flag.clone(),
        )
        .watching(self.destination.clone())
    }

    fn open_source(&self, unsettled: &Unsettled) -> Result<(PathBuf, (File, Metadata))> {
        let interrupted = || {
            let makes_way = self.superseded.load(Ordering::Relaxed);
            self.cancel_flag.load(Ordering::Relaxed) || makes_way && !unsettled.holds_an_old_file()
        };
        self.sources.open_where_it_is_now(
            self.job_id,
            &self.job.local_path,
            interrupted,
            open_source,
        )
    }
}

#[derive(Default)]
struct AttemptTrace {
    logged_in: Arc<AtomicBool>,
    sent_bytes: bool,
}

// Progress is what the server holds, not what was sent: sent bytes may still sit in a buffer.
#[derive(Default)]
struct DropRecord {
    contents: Option<SourceFingerprint>,
    since_progress: u32,
    furthest_held: u64,
    last_drop: Option<TransferError>,
}

impl DropRecord {
    // How far the server got with other contents says nothing about these.
    fn start_over_if_the_contents_changed(&mut self, contents: &SourceFingerprint) -> bool {
        let changed = self
            .contents
            .as_ref()
            .is_some_and(|earlier| earlier != contents);
        if changed {
            *self = Self::default();
        }
        self.contents = Some(contents.clone());
        changed
    }

    fn add(&mut self, drop: TransferError) {
        self.since_progress = self.since_progress.saturating_add(1);
        self.last_drop = Some(drop);
    }

    // How far the last attempt got shows only when the next one asks the server.
    fn note_held_by_server(&mut self, held: u64, max_attempts: u32) -> Result<()> {
        if held > self.furthest_held {
            self.furthest_held = held;
            self.since_progress = self.since_progress.min(1);
        } else if self.since_progress >= max_attempts
            && let Some(last_drop) = self.last_drop.take()
        {
            return Err(last_drop);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NextStep {
    WaitForServer,
    TryAgain,
    GiveUp,
}

fn next_step(
    failure: &TransferError,
    logged_in: bool,
    drops_since_progress: u32,
    sent_bytes: bool,
    max_attempts: u32,
) -> NextStep {
    match (failure.is_retryable(), logged_in) {
        (false, _) => NextStep::GiveUp,
        (true, false) => NextStep::WaitForServer,
        // An attempt that sent bytes may have got further; the next one asks the server.
        (true, true) if drops_since_progress < max_attempts || sent_bytes => NextStep::TryAgain,
        (true, true) => NextStep::GiveUp,
    }
}

fn attempt_upload(
    input: &AttemptInput,
    trace: &mut AttemptTrace,
    progress: &mut ProgressReporter,
    unsettled: &mut Unsettled,
    drops: &mut DropRecord,
) -> Result<Attempted> {
    let destination = &input.job.destination;
    // A file that cannot be read fails at once, not when the server gets round to answering. An old
    // file renamed aside on the server still has to be settled first.
    if !unsettled.holds_an_old_file() {
        input.open_source(unsettled)?;
    }
    let mut server_wait = input.server_wait();
    if !unsettled.holds_an_old_file() {
        server_wait = server_wait.ending_before_login_once(input.superseded.clone());
    }
    trace.logged_in = server_wait.login_flag();
    let mut transport = connect_transport(
        destination,
        server_wait,
        input.options.trusted_host_keys.as_ref(),
    )?;
    transport.ensure_remote_directory(&destination.remote_directory)?;
    settle_old_file_moved_aside(transport.as_mut(), unsettled)?;
    // A file may be held for longer than a server keeps a quiet connection.
    if input.sources.is_held(input.job_id) {
        return Ok(Attempted::SourceChanged);
    }
    let mut source = read_source(input.open_source(unsettled)?)?;
    if drops.start_over_if_the_contents_changed(&source.fingerprint) {
        unsettled.forget_unanswered_rename();
    }
    let wanted = placement_named(
        &destination.remote_directory,
        input.wanted_file_name,
        &source.fingerprint,
    );
    if let Some(remote_file_name) = settle_earlier_attempt(
        transport.as_mut(),
        &wanted,
        input.job.if_exists,
        source.total_bytes,
        unsettled,
    )? {
        return Ok(Attempted::Delivered(Delivery::Sent { remote_file_name }));
    }
    let placement = choose_placement(
        transport.as_mut(),
        &destination.remote_directory,
        input.wanted_file_name,
        input.job.if_exists,
        &source.fingerprint,
    )?;
    let Some(placement) = placement else {
        claim_or_give_up(input.claims.claim_the_final_name(input.job_id))?;
        return Ok(Attempted::Delivered(Delivery::Skipped));
    };
    claim_or_give_up(input.claims.claim_sending(input.job_id))?;
    send_into_part_file(
        input,
        transport.as_mut(),
        &mut source,
        &placement,
        progress,
        trace,
        drops,
    )?;
    if source.has_changed_since_it_was_opened()? {
        return Ok(Attempted::SourceChanged);
    }
    drop(source);
    claim_or_give_up(input.claims.claim_the_final_name(input.job_id))?;
    move_part_file_into_place(transport.as_mut(), &placement, unsettled)?;
    Ok(Attempted::Delivered(Delivery::Sent {
        remote_file_name: placement.file_name,
    }))
}

// A claim is refused only for a job its owner has withdrawn.
fn claim_or_give_up(claimed: bool) -> Result<()> {
    match claimed {
        true => Ok(()),
        false => Err(TransferError::Canceled),
    }
}

fn send_into_part_file(
    input: &AttemptInput,
    transport: &mut dyn Transport,
    source: &mut Source,
    placement: &Placement,
    progress: &mut ProgressReporter,
    trace: &mut AttemptTrace,
    drops: &mut DropRecord,
) -> Result<()> {
    let held = transport
        .remote_file_size(&placement.part_path)?
        .unwrap_or(0);
    drops.note_held_by_server(held.min(source.total_bytes), input.options.max_attempts)?;
    let resume_offset = if held < source.total_bytes { held } else { 0 };
    if resume_offset >= source.total_bytes {
        return Ok(());
    }
    source.content.seek(SeekFrom::Start(resume_offset))?;
    transport.upload_file(
        &mut source.content,
        &placement.part_path,
        resume_offset,
        &mut |bytes_sent| {
            trace.sent_bytes = true;
            progress.report(bytes_sent, source.total_bytes, input.cancel_flag)
        },
    )
}

// Opened afresh for every attempt, so that nothing holds the file while the queue waits, and what
// goes out is what the file holds then.
struct Source {
    local_path: PathBuf,
    content: File,
    total_bytes: u64,
    modified: Option<SystemTime>,
    fingerprint: SourceFingerprint,
}

impl Source {
    // A file replaced by a rename leaves the open one as it was, complete.
    fn has_changed_since_it_was_opened(&self) -> Result<bool> {
        let now = self
            .content
            .metadata()
            .map_err(|failure| unreadable(&self.local_path, failure))?;
        Ok(now.len() != self.total_bytes || now.modified().ok() != self.modified)
    }
}

fn open_source(local_path: &Path) -> Result<(File, Metadata)> {
    let content = File::open(local_path).map_err(|failure| unreadable(local_path, failure))?;
    let metadata = content
        .metadata()
        .map_err(|failure| unreadable(local_path, failure))?;
    Ok((content, metadata))
}

fn read_source((local_path, (content, metadata)): (PathBuf, (File, Metadata))) -> Result<Source> {
    let fingerprint = SourceFingerprint::of_content(&content)
        .map_err(|failure| unreadable(&local_path, failure))?;
    Ok(Source {
        local_path,
        content,
        total_bytes: metadata.len(),
        modified: metadata.modified().ok(),
        fingerprint,
    })
}

fn unreadable(local_path: &Path, failure: std::io::Error) -> TransferError {
    TransferError::LocalFileUnreadable {
        path: local_path.display().to_string(),
        message: failure.to_string(),
    }
}

fn remote_file_name_of(local_path: &Path, override_name: Option<&str>) -> Result<String> {
    if let Some(name) = override_name {
        return Ok(name.into());
    }
    let file_name = local_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| TransferError::LocalFileNameNotUtf8 {
            path: local_path.display().to_string(),
        })?;
    Ok(file_name.into())
}

fn reject_control_characters(remote_name: &str) -> Result<()> {
    if remote_name.chars().any(char::is_control) {
        return Err(TransferError::RemoteNameHasControlCharacter {
            name: remote_name.to_owned(),
        });
    }
    Ok(())
}

fn retry_delay(first_retry_delay: Duration, attempt: u32) -> Duration {
    let backoff_shift = attempt.saturating_sub(1).min(16);
    first_retry_delay
        .saturating_mul(1u32 << backoff_shift)
        .min(MAX_RETRY_DELAY)
}

// Only this worker knows of an old file it has renamed aside on the server, so it stays until that is
// settled.
fn must_make_way(signals: &JobSignals, unsettled: &Unsettled) -> bool {
    signals.superseded.load(Ordering::Relaxed) && !unsettled.holds_an_old_file()
}

fn wait_before_next_attempt(
    delay: Duration,
    signals: &JobSignals,
    unsettled: &Unsettled,
) -> Result<()> {
    let wake_at = Instant::now() + delay;
    loop {
        // A hand-in also asks to try now, so whether to make way is decided first.
        if signals.cancel.load(Ordering::Relaxed) || must_make_way(signals, unsettled) {
            return Err(TransferError::Canceled);
        }
        let remaining = wake_at.saturating_duration_since(Instant::now());
        let moved = signals.destination.check().is_err();
        if signals.try_now.swap(false, Ordering::Relaxed) || moved || remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(CANCEL_POLL_INTERVAL));
    }
}

struct ProgressReporter {
    job_id: JobId,
    events: Sender<UploadEvent>,
    last_report: Option<Instant>,
}

impl ProgressReporter {
    fn report(
        &mut self,
        bytes_sent: u64,
        bytes_total: u64,
        cancel_flag: &AtomicBool,
    ) -> Result<()> {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(TransferError::Canceled);
        }
        let now = Instant::now();
        let due = self
            .last_report
            .is_none_or(|last| now - last >= PROGRESS_INTERVAL);
        if due || bytes_sent == bytes_total {
            let _ = self.events.send(UploadEvent::Progress {
                job: self.job_id,
                bytes_sent,
                bytes_total,
            });
            self.last_report = Some(now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Credential, IfExists, Protocol, ResolvedDestination};

    // Often enough that a retry overtaking the worker's completion shows up.
    const RETRY_ROUNDS: usize = 3_000;

    fn a_job_uploading(local_path: &str) -> UploadJob {
        UploadJob {
            local_path: PathBuf::from(local_path),
            destination: ResolvedDestination {
                protocol: Protocol::Ftp,
                host: "127.0.0.1".into(),
                port: 1,
                username: "photographer".into(),
                remote_directory: String::new(),
                passive_mode: true,
                credential: Credential::Password("correct horse".into()),
                pinned_certificate: None,
            },
            remote_file_name: Some("photo.jpg".into()),
            if_exists: IfExists::default(),
        }
    }

    #[test]
    fn a_job_that_panics_fails_and_frees_its_slot_and_remote_name_for_the_next_one() {
        let (events, received) = mpsc::channel();
        let options = QueueOptions {
            parallel_uploads_per_destination: 1,
            ..QueueOptions::default()
        };
        let upload: Upload = |_, job, _, _, _, _| {
            assert!(!job.local_path.ends_with("a.jpg"), "uploading fails");
            Ok(Delivery::Skipped)
        };
        let queue = UploadQueue::start_uploading_with(events, Uploading { options, upload });

        let failing = queue.enqueue(a_job_uploading("a.jpg"));
        let next = queue.enqueue(a_job_uploading("b.jpg"));

        let ends: Vec<(JobId, Option<String>)> =
            std::iter::from_fn(|| received.recv_timeout(Duration::from_secs(5)).ok())
                .filter_map(|event| match event {
                    UploadEvent::Failed { job, reason, .. } => Some((job, Some(reason))),
                    UploadEvent::Skipped { job, .. } => Some((job, None)),
                    _ => None,
                })
                .take(2)
                .collect();
        let stopped = Some("the work stopped unexpectedly".to_owned());
        assert_eq!(ends, [(failing, stopped), (next, None)]);
        queue.shutdown();
    }

    #[test]
    fn a_retry_sent_as_soon_as_the_failure_arrives_is_taken() {
        let (events, received) = mpsc::channel();
        let queue = UploadQueue::start(events);
        let job = queue.enqueue(UploadJob {
            local_path: PathBuf::from("/no/such/file.jpg"),
            destination: ResolvedDestination {
                protocol: Protocol::Ftp,
                host: "127.0.0.1".into(),
                port: 1,
                username: "photographer".into(),
                remote_directory: String::new(),
                passive_mode: true,
                credential: Credential::Password("correct horse".into()),
                pinned_certificate: None,
            },
            remote_file_name: None,
            if_exists: IfExists::default(),
        });

        for round in 0..RETRY_ROUNDS {
            loop {
                match received.recv_timeout(Duration::from_secs(5)) {
                    Ok(UploadEvent::Failed { .. }) => break,
                    Ok(_) => {}
                    Err(_) => panic!("retry {round} was ignored"),
                }
            }
            queue.retry(job);
        }
        queue.shutdown();
    }

    #[test]
    fn only_drops_after_the_login_count_toward_giving_up() {
        use NextStep::{GiveUp, TryAgain, WaitForServer};
        let host = || "ftp.example.com".to_owned();
        let unreachable = TransferError::HostUnreachable { host: host() };
        let dropped = TransferError::ConnectionDropped { host: host() };
        let silent = TransferError::ServerSilent {
            host: host(),
            awaited: "the login",
        };
        let refused = TransferError::LoginRefused {
            username: "photographer".into(),
            host: host(),
        };
        let (before_login, after_login) = (false, true);
        let (nothing_sent, some_sent) = (false, true);
        let cases = [
            (&unreachable, before_login, 1, nothing_sent, WaitForServer),
            (&dropped, before_login, 1, nothing_sent, WaitForServer),
            (&silent, before_login, 99, nothing_sent, WaitForServer),
            (&dropped, after_login, 1, nothing_sent, TryAgain),
            (&silent, after_login, 4, nothing_sent, TryAgain),
            // An FTP data connection that cannot be opened.
            (&unreachable, after_login, 1, nothing_sent, TryAgain),
            (&dropped, after_login, 5, nothing_sent, GiveUp),
            (&dropped, after_login, 5, some_sent, TryAgain),
            (&refused, before_login, 1, nothing_sent, GiveUp),
            (
                &TransferError::RemoteDiskFull,
                after_login,
                1,
                some_sent,
                GiveUp,
            ),
        ];

        for (failure, logged_in, drops, sent_bytes, expected) in cases {
            assert_eq!(
                next_step(failure, logged_in, drops, sent_bytes, 5),
                expected,
                "{failure}, logged in {logged_in}, drop {drops}, sent {sent_bytes}"
            );
        }
    }

    #[test]
    fn retry_delays_double_and_cap_at_sixty_seconds() {
        let first = Duration::from_secs(1);
        assert_eq!(retry_delay(first, 1), Duration::from_secs(1));
        assert_eq!(retry_delay(first, 2), Duration::from_secs(2));
        assert_eq!(retry_delay(first, 4), Duration::from_secs(8));
        assert_eq!(retry_delay(first, 10), Duration::from_secs(60));
    }
}
