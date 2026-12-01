use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use cull_core::{CardId, IngestEvent};

use crate::card_reader::{StagedShot, read_in_filename_order};
use crate::card_slots::CardSlots;
use crate::copy::{CopiedShot, CopyContext, PendingShot, copy_shot};
use crate::stream::copy_streamed_file;
use crate::{Card, IngestError};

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

pub(crate) struct CardJob {
    pub(crate) card: Card,
    pub(crate) shots: Vec<PendingShot>,
    pub(crate) context: Arc<CopyContext>,
    pub(crate) events: SyncSender<IngestEvent>,
    pub(crate) slots: Arc<CardSlots>,
    pub(crate) cancelled: Arc<AtomicBool>,
}

impl CardJob {
    fn emit(&self, event: IngestEvent) {
        let _ = self.events.send(event);
    }
}

enum ShotOutcome {
    CopiedPhoto(Box<CopiedShot>),
    CopiedFile,
    Skipped,
    Failed(IngestError),
}

pub(crate) fn ingest_card(job: CardJob) -> CardSummary {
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

fn write_in_filename_order(job: &CardJob, staged_shots: Receiver<StagedShot>, tally: &mut Tally) {
    for staged in staged_shots {
        let (pending, outcome) = copy_staged_shot(job, staged);
        if matches!(outcome, ShotOutcome::Failed(IngestError::Cancelled)) {
            continue;
        }
        tally.record(pending, &outcome);
        if let Some(event) = shot_event(job.card.id(), pending, outcome) {
            job.emit(event);
        }
        job.emit(tally.progress_event(job.card.id()));
    }
}

fn copy_staged_shot<'a>(job: &CardJob, staged: StagedShot<'a>) -> (&'a PendingShot, ShotOutcome) {
    let (pending, copied) = match staged {
        StagedShot::AlreadyIngested(pending) => return (pending, ShotOutcome::Skipped),
        StagedShot::InMemory(pending, read) => {
            let copied = read
                .and_then(|bytes| copy_shot(&job.context, &job.card, pending, &bytes))
                .map(|copied| ShotOutcome::CopiedPhoto(Box::new(copied)));
            (pending, copied)
        }
        StagedShot::Streaming(pending, chunks) => {
            let copied = copy_streamed_file(&job.context, &job.card, pending, chunks)
                .map(|()| ShotOutcome::CopiedFile);
            (pending, copied)
        }
    };
    (pending, copied.unwrap_or_else(ShotOutcome::Failed))
}

fn shot_event(card: CardId, pending: &PendingShot, outcome: ShotOutcome) -> Option<IngestEvent> {
    let id = pending.id;
    match outcome {
        ShotOutcome::CopiedPhoto(copied) => Some(IngestEvent::FileCopied {
            card,
            record: copied.record,
            preview_jpeg: copied.preview_jpeg,
        }),
        ShotOutcome::CopiedFile => None,
        ShotOutcome::Skipped => pending.shot.is_photo().then(|| IngestEvent::FileSkipped {
            card,
            id,
            reason: "already ingested".to_owned(),
        }),
        ShotOutcome::Failed(failure) => Some(IngestEvent::FileFailed {
            card,
            id,
            error: failure.to_string(),
        }),
    }
}

fn emit_card_listed(job: &CardJob) {
    let files = job
        .shots
        .iter()
        .filter(|pending| pending.shot.is_photo())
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
            ShotOutcome::CopiedPhoto(_) | ShotOutcome::CopiedFile => {
                self.files_copied += 1;
                self.bytes_copied += shot_bytes;
            }
            ShotOutcome::Skipped => self.files_skipped += 1,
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

fn total_bytes(shots: &[PendingShot]) -> u64 {
    shots.iter().map(|pending| pending.shot.total_bytes()).sum()
}
