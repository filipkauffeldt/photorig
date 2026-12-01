use std::fs;
use std::io;
use std::path::{self, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cull_core::{CardId, ImageId, IngestEvent};
use cull_preview::THUMBNAIL_EDGE;
use xxhash_rust::xxh3::xxh3_64;

use crate::copy::{
    CopiedShot, CopyContext, CopySettings, PendingShot, ShotBytes, SkipReason, copy_shot,
};
use crate::destination::ReservedStems;
use crate::ledger::{Enlistment, FileKey, Ledger};
use crate::listing::{Shot, SourceFile, list_shots_in_filename_order};
use crate::source::read_whole_file;
use crate::{Card, IngestError, Layout, MetadataWriter};

pub const MAX_CONCURRENT_CARDS: usize = 5;

pub struct IngestPlan {
    pub destination: PathBuf,
    pub backup: Option<PathBuf>,
    pub layout: Layout,
    pub verify: bool,
    pub ledger_path: PathBuf,
    pub first_sequence_number: Option<u32>,
    pub preview_long_edge: u32,
    pub metadata: Option<MetadataWriter>,
}

impl IngestPlan {
    pub fn new(destination: PathBuf, ledger_path: PathBuf) -> Self {
        Self {
            destination,
            backup: None,
            layout: Layout::default(),
            verify: false,
            ledger_path,
            first_sequence_number: None,
            preview_long_edge: THUMBNAIL_EDGE,
            metadata: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardOutcome {
    Completed,
    Cancelled,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSummary {
    pub card: CardId,
    pub outcome: CardOutcome,
    pub files_total: u32,
    pub files_copied: u32,
    pub files_skipped: u32,
    pub files_failed: u32,
    pub bytes_copied: u64,
    pub elapsed: Duration,
}

#[derive(Debug)]
pub struct RejectedCard {
    pub card: Card,
    pub reason: IngestError,
}

pub struct IngestSession {
    context: Arc<CopyContext>,
    events: SyncSender<IngestEvent>,
    slots: Arc<CardSlots>,
    cancelled: Arc<AtomicBool>,
    next_sequence_number: u32,
    workers: Vec<(CardId, JoinHandle<CardSummary>)>,
}

impl IngestSession {
    pub fn start(plan: IngestPlan, events: SyncSender<IngestEvent>) -> Result<Self, IngestError> {
        let roots = destination_roots(&plan)?;
        let ledger = Ledger::open(&plan.ledger_path)?;
        let next_sequence_number = match plan.first_sequence_number {
            Some(requested) => requested,
            None => ledger
                .highest_sequence_number()?
                .map_or(1, |highest| highest + 1),
        };
        let settings = CopySettings {
            roots,
            layout: plan.layout,
            verify: plan.verify,
            metadata: plan.metadata,
            preview_long_edge: plan.preview_long_edge,
        };
        Ok(Self {
            context: Arc::new(CopyContext {
                settings,
                ledger,
                reserved_stems: ReservedStems::default(),
            }),
            events,
            slots: Arc::new(CardSlots::new(MAX_CONCURRENT_CARDS)),
            cancelled: Arc::default(),
            next_sequence_number,
            workers: Vec::new(),
        })
    }

    pub fn add_cards(&mut self, cards: Vec<Card>) -> Vec<RejectedCard> {
        let mut rejected = Vec::new();
        for (card, listing) in list_cards_in_parallel(cards) {
            match listing.and_then(|shots| self.enlist_card(&card, shots)) {
                Ok(pending_shots) => self.start_card_worker(card, pending_shots),
                Err(reason) => rejected.push(RejectedCard { card, reason }),
            }
        }
        rejected
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn finish(self) -> Vec<CardSummary> {
        self.workers
            .into_iter()
            .map(|(_, worker)| worker.join().expect("card workers never panic"))
            .collect()
    }

    fn enlist_card(
        &mut self,
        card: &Card,
        shots: Vec<Shot>,
    ) -> Result<Vec<PendingShot>, IngestError> {
        self.reject_running_card(card.id())?;
        reject_destination_on_card(&self.context.settings.roots, card)?;
        let keys_to_enlist: Vec<Vec<FileKey>> = shots
            .iter()
            .filter(|shot| !shot.is_unsupported())
            .map(|shot| file_keys(card, shot))
            .collect();
        let enlistments = self
            .context
            .ledger
            .enlist_shots(&keys_to_enlist, &mut self.next_sequence_number)?;
        Ok(pending_shots(card, shots, enlistments))
    }

    fn reject_running_card(&self, card: CardId) -> Result<(), IngestError> {
        let is_running = self
            .workers
            .iter()
            .any(|(running, worker)| *running == card && !worker.is_finished());
        if is_running {
            return Err(IngestError::CardAlreadyRunning);
        }
        Ok(())
    }

    fn start_card_worker(&mut self, card: Card, shots: Vec<PendingShot>) {
        let id = card.id();
        let job = CardJob {
            card,
            shots,
            context: Arc::clone(&self.context),
            events: self.events.clone(),
            slots: Arc::clone(&self.slots),
            cancelled: Arc::clone(&self.cancelled),
        };
        self.workers
            .push((id, thread::spawn(move || ingest_card(job))));
    }
}

struct CardJob {
    card: Card,
    shots: Vec<PendingShot>,
    context: Arc<CopyContext>,
    events: SyncSender<IngestEvent>,
    slots: Arc<CardSlots>,
    cancelled: Arc<AtomicBool>,
}

impl CardJob {
    fn emit(&self, event: IngestEvent) {
        let _ = self.events.send(event);
    }
}

enum StagedShot<'a> {
    Skipped(&'a PendingShot, SkipReason),
    Read(&'a PendingShot, Result<ShotBytes, IngestError>),
}

enum ShotOutcome {
    Copied(Box<CopiedShot>),
    Skipped(SkipReason),
    Failed(IngestError),
}

fn ingest_card(job: CardJob) -> CardSummary {
    emit_card_listed(&job);
    let _slot = job.slots.occupy();
    let started = Instant::now();
    let mut tally = Tally::new(&job);
    let outcome = thread::scope(|scope| {
        let (staged_sender, staged_shots) = mpsc::sync_channel(0);
        let reader = scope.spawn(|| read_in_filename_order(&job, staged_sender));
        write_in_filename_order(&job, staged_shots, &mut tally);
        reader.join().expect("the card reader never panics")
    });
    emit_card_ended(&job, outcome);
    tally.into_summary(job.card.id(), outcome, started.elapsed())
}

fn read_in_filename_order<'a>(
    job: &'a CardJob,
    staged_shots: SyncSender<StagedShot<'a>>,
) -> CardOutcome {
    for pending in &job.shots {
        if job.cancelled.load(Ordering::Relaxed) {
            return CardOutcome::Cancelled;
        }
        let staged = match pending.skip_reason {
            Some(reason) => StagedShot::Skipped(pending, reason),
            None => StagedShot::Read(pending, read_shot(&job.card, &pending.shot)),
        };
        if was_card_removed(&staged) {
            return CardOutcome::Removed;
        }
        if staged_shots.send(staged).is_err() {
            return CardOutcome::Cancelled;
        }
    }
    CardOutcome::Completed
}

fn read_shot(card: &Card, shot: &Shot) -> Result<ShotBytes, IngestError> {
    let read = |file: &SourceFile| {
        read_whole_file(file, card.read_limit()).map_err(|source| IngestError::ReadSource {
            path: file.path.clone(),
            source,
        })
    };
    Ok(ShotBytes {
        primary: read(&shot.primary)?,
        companion: shot.companion.as_ref().map(read).transpose()?,
    })
}

fn was_card_removed(staged: &StagedShot) -> bool {
    let StagedShot::Read(pending, Err(IngestError::ReadSource { source, .. })) = staged else {
        return false;
    };
    let folder_is_gone = pending
        .shot
        .primary
        .path
        .parent()
        .is_some_and(|folder| !folder.is_dir());
    source.kind() != io::ErrorKind::UnexpectedEof && folder_is_gone
}

fn write_in_filename_order(job: &CardJob, staged_shots: Receiver<StagedShot>, tally: &mut Tally) {
    for staged in staged_shots {
        let (pending, outcome) = copy_staged_shot(job, staged);
        tally.record(pending, &outcome);
        job.emit(shot_event(job.card.id(), pending, outcome));
        job.emit(tally.progress_event(job.card.id()));
    }
}

fn copy_staged_shot<'a>(job: &CardJob, staged: StagedShot<'a>) -> (&'a PendingShot, ShotOutcome) {
    match staged {
        StagedShot::Skipped(pending, reason) => (pending, ShotOutcome::Skipped(reason)),
        StagedShot::Read(pending, read) => {
            let copied = read.and_then(|bytes| copy_shot(&job.context, &job.card, pending, &bytes));
            let outcome = match copied {
                Ok(copied) => ShotOutcome::Copied(Box::new(copied)),
                Err(failure) => ShotOutcome::Failed(failure),
            };
            (pending, outcome)
        }
    }
}

fn shot_event(card: CardId, pending: &PendingShot, outcome: ShotOutcome) -> IngestEvent {
    let id = pending.id;
    match outcome {
        ShotOutcome::Copied(copied) => IngestEvent::FileCopied {
            card,
            record: copied.record,
            preview_jpeg: copied.preview_jpeg,
        },
        ShotOutcome::Skipped(reason) => IngestEvent::FileSkipped {
            card,
            id,
            reason: reason.description().to_owned(),
        },
        ShotOutcome::Failed(failure) => IngestEvent::FileFailed {
            card,
            id,
            error: failure.to_string(),
        },
    }
}

fn emit_card_listed(job: &CardJob) {
    let files = job
        .shots
        .iter()
        .map(|pending| (pending.id, pending.shot.primary.path.clone()))
        .collect();
    job.emit(IngestEvent::CardListed {
        card: job.card.id(),
        files,
        total_bytes: total_bytes(&job.shots),
    });
}

fn emit_card_ended(job: &CardJob, outcome: CardOutcome) {
    let card = job.card.id();
    job.emit(match outcome {
        CardOutcome::Completed | CardOutcome::Cancelled => IngestEvent::CardFinished { card },
        CardOutcome::Removed => IngestEvent::CardRemoved { card },
    });
}

struct Tally {
    files_total: u32,
    bytes_total: u64,
    bytes_done: u64,
    bytes_copied: u64,
    files_copied: u32,
    files_skipped: u32,
    files_failed: u32,
}

impl Tally {
    fn new(job: &CardJob) -> Self {
        Self {
            files_total: job.shots.len() as u32,
            bytes_total: total_bytes(&job.shots),
            bytes_done: 0,
            bytes_copied: 0,
            files_copied: 0,
            files_skipped: 0,
            files_failed: 0,
        }
    }

    fn record(&mut self, pending: &PendingShot, outcome: &ShotOutcome) {
        let shot_bytes = pending.shot.total_bytes();
        self.bytes_done += shot_bytes;
        match outcome {
            ShotOutcome::Copied(_) => {
                self.files_copied += 1;
                self.bytes_copied += shot_bytes;
            }
            ShotOutcome::Skipped(_) => self.files_skipped += 1,
            ShotOutcome::Failed(_) => self.files_failed += 1,
        }
    }

    fn progress_event(&self, card: CardId) -> IngestEvent {
        IngestEvent::Progress {
            card,
            files_done: self.files_copied + self.files_skipped + self.files_failed,
            files_total: self.files_total,
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
        }
    }

    fn into_summary(self, card: CardId, outcome: CardOutcome, elapsed: Duration) -> CardSummary {
        CardSummary {
            card,
            outcome,
            files_total: self.files_total,
            files_copied: self.files_copied,
            files_skipped: self.files_skipped,
            files_failed: self.files_failed,
            bytes_copied: self.bytes_copied,
            elapsed,
        }
    }
}

struct CardSlots {
    free: Mutex<usize>,
    freed: Condvar,
}

impl CardSlots {
    fn new(count: usize) -> Self {
        Self {
            free: Mutex::new(count),
            freed: Condvar::new(),
        }
    }

    fn occupy(&self) -> OccupiedSlot<'_> {
        let free = self.free.lock().expect("the slot count is never poisoned");
        let mut free = self
            .freed
            .wait_while(free, |free| *free == 0)
            .expect("the slot count is never poisoned");
        *free -= 1;
        OccupiedSlot(self)
    }
}

struct OccupiedSlot<'a>(&'a CardSlots);

impl Drop for OccupiedSlot<'_> {
    fn drop(&mut self) {
        *self
            .0
            .free
            .lock()
            .expect("the slot count is never poisoned") += 1;
        self.0.freed.notify_one();
    }
}

fn list_cards_in_parallel(cards: Vec<Card>) -> Vec<(Card, Result<Vec<Shot>, IngestError>)> {
    let listings: Vec<_> = thread::scope(|scope| {
        let listers: Vec<_> = cards
            .iter()
            .map(|card| scope.spawn(|| list_shots_in_filename_order(card.root())))
            .collect();
        listers
            .into_iter()
            .map(|lister| lister.join().expect("listing never panics"))
            .collect()
    });
    cards.into_iter().zip(listings).collect()
}

fn destination_roots(plan: &IngestPlan) -> Result<Vec<PathBuf>, IngestError> {
    let primary = resolved_path(&plan.destination)?;
    let backup = plan.backup.as_deref().map(resolved_path).transpose()?;
    if backup.as_ref() == Some(&primary) {
        return Err(IngestError::BackupIsDestination);
    }
    Ok(std::iter::once(primary).chain(backup).collect())
}

fn resolved_path(folder: &Path) -> Result<PathBuf, IngestError> {
    let absolute = path::absolute(folder).map_err(|source| IngestError::WriteDestination {
        path: folder.to_owned(),
        source,
    })?;
    let resolved = absolute
        .ancestors()
        .find_map(|ancestor| {
            let real_ancestor = fs::canonicalize(ancestor).ok()?;
            let rest = absolute.strip_prefix(ancestor).ok()?;
            Some(
                real_ancestor
                    .components()
                    .chain(rest.components())
                    .collect(),
            )
        })
        .unwrap_or(absolute);
    Ok(resolved)
}

fn reject_destination_on_card(roots: &[PathBuf], card: &Card) -> Result<(), IngestError> {
    match roots.iter().find(|root| root.starts_with(card.root())) {
        Some(root) => Err(IngestError::DestinationOnCard {
            destination: root.clone(),
            card: card.root().to_owned(),
        }),
        None => Ok(()),
    }
}

fn pending_shots(card: &Card, shots: Vec<Shot>, enlistments: Vec<Enlistment>) -> Vec<PendingShot> {
    let mut enlistments = enlistments.into_iter();
    shots
        .into_iter()
        .map(|shot| {
            let keys = file_keys(card, &shot);
            let enlistment = match shot.is_unsupported() {
                true => None,
                false => enlistments.next(),
            };
            let skip_reason = match enlistment {
                None => Some(SkipReason::UnsupportedMedia),
                Some(enlisted) => enlisted
                    .already_ingested
                    .then_some(SkipReason::AlreadyIngested),
            };
            PendingShot {
                id: image_id(&keys[0]),
                sequence_number: enlistment.map_or(0, |enlisted| enlisted.sequence_number),
                shot,
                keys,
                skip_reason,
            }
        })
        .collect()
}

fn file_keys(card: &Card, shot: &Shot) -> Vec<FileKey> {
    shot.files()
        .map(|file| FileKey::new(card.identity(), file))
        .collect()
}

fn image_id(primary_key: &FileKey) -> ImageId {
    ImageId(xxh3_64(primary_key.fingerprint().as_bytes()))
}

fn total_bytes(shots: &[PendingShot]) -> u64 {
    shots.iter().map(|pending| pending.shot.total_bytes()).sum()
}
