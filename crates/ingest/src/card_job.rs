use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use photorig_core::{CardId, FileCounts, FileTiming, IngestEvent};

use crate::card_reader::{PhotoBytes, StagedShot, UnreadVoiceMemo, read_in_filename_order};
use crate::card_slots::CardSlots;
use crate::clip_picture::add_missing_clip_pictures;
use crate::copy::{
    CopiedShot, CopyContext, CopyMeasures, PendingShot, copy_files_beside_a_streamed_picture,
    copy_shot, file_name_of,
};
use crate::stream::{StreamedCopy, copy_streamed_file};
use crate::video::record_copied_video;
use crate::{Card, IngestError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardOutcome {
    Completed,
    Cancelled,
    Removed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSummary {
    pub card: CardId,
    pub outcome: CardOutcome,
    pub files_total: u32,
    pub counts: FileCounts,
    pub bytes_copied: u64,
    pub timing: FileTiming,
    pub elapsed: Duration,
}

pub(crate) struct CardJob {
    pub(crate) card: Card,
    pub(crate) shots: Vec<PendingShot>,
    pub(crate) context: Arc<CopyContext>,
    pub(crate) events: SyncSender<IngestEvent>,
    pub(crate) slots: Arc<CardSlots>,
    pub(crate) cancellation: Cancellation,
}

pub(crate) struct Cancellation {
    pub(crate) of_the_session: Arc<AtomicBool>,
    pub(crate) of_this_card: Arc<AtomicBool>,
}

impl Cancellation {
    pub(crate) fn is_requested(&self) -> bool {
        self.of_the_session.load(Ordering::Relaxed) || self.of_this_card.load(Ordering::Relaxed)
    }
}

impl CardJob {
    fn emit(&self, event: IngestEvent) {
        let _ = self.events.send(event);
    }
}

enum ShotOutcome {
    CopiedWithRecord(Box<CopiedShot>),
    CopiedFile,
    Skipped,
    Failed(IngestError),
}

pub(crate) fn ingest_card(job: CardJob) -> CardSummary {
    emit_card_listed(&job);
    let _slot = job.slots.occupy();
    let started = Instant::now();
    let mut tally = Tally::new(&job);
    // A panic on any of this card's threads fails this card only.
    let outcome = catch_unwind(AssertUnwindSafe(|| copy_every_shot(&job, &mut tally)))
        .unwrap_or(CardOutcome::Failed);
    emit_card_ended(&job, outcome);
    tally.into_summary(job.card.id(), outcome, started.elapsed())
}

fn copy_every_shot(job: &CardJob, tally: &mut Tally) -> CardOutcome {
    thread::scope(|scope| {
        let (staged_sender, staged_shots) = mpsc::sync_channel(0);
        let reader = scope.spawn(|| read_in_filename_order(job, staged_sender));
        write_in_filename_order(job, staged_shots, tally);
        reader
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

fn write_in_filename_order(job: &CardJob, staged_shots: Receiver<StagedShot>, tally: &mut Tally) {
    for staged in staged_shots {
        let staged = copy_staged_shot(job, staged);
        add_missing_clip_pictures(&job.context, staged.pending);
        if matches!(staged.outcome, ShotOutcome::Failed(IngestError::Cancelled)) {
            continue;
        }
        tally.record(staged.readable_shot(), &staged.outcome, staged.measures);
        let timing = timing_event(job, staged.pending, &staged.outcome, staged.measures.timing);
        report_skipped_metadata(job, &staged.outcome, tally);
        if let Some(event) = joined_event(job.card.id(), staged.pending, &staged.outcome) {
            job.emit(event);
        }
        if let Some(event) = shot_event(job.card.id(), staged.pending, staged.outcome) {
            job.emit(event);
        }
        if let Some(event) = timing {
            job.emit(event);
        }
        if let Some(memo) = staged.unread_voice_memo {
            tally.record_unread_voice_memo();
            job.emit(voice_memo_failure_event(job.card.id(), memo));
        }
        job.emit(tally.progress_event(job.card.id()));
    }
}

struct FinishedShot<'a> {
    pending: &'a PendingShot,
    outcome: ShotOutcome,
    measures: CopyMeasures,
    unread_voice_memo: Option<Box<UnreadVoiceMemo>>,
}

impl FinishedShot<'_> {
    fn readable_shot(&self) -> &PendingShot {
        self.unread_voice_memo
            .as_ref()
            .map_or(self.pending, |memo| &memo.shot_without_it)
    }
}

fn copy_staged_shot<'a>(job: &CardJob, staged: StagedShot<'a>) -> FinishedShot<'a> {
    match staged {
        StagedShot::NothingToCopy(pending) => FinishedShot::without_voice_memo(
            pending,
            outcome_without_copying(pending),
            CopyMeasures::default(),
        ),
        StagedShot::InMemory(pending, Ok(read)) => copy_photo(job, pending, read),
        StagedShot::InMemory(pending, Err(failure)) => FinishedShot::without_voice_memo(
            pending,
            ShotOutcome::Failed(failure),
            CopyMeasures::default(),
        ),
        StagedShot::Streaming(pending, chunks) => {
            match copy_streamed_file(&job.context, &job.card, pending, chunks) {
                Ok(streamed) => finish_streamed_shot(job, pending, streamed),
                Err(failure) => FinishedShot::without_voice_memo(
                    pending,
                    ShotOutcome::Failed(failure),
                    CopyMeasures::default(),
                ),
            }
        }
    }
}

fn finish_streamed_shot<'a>(
    job: &CardJob,
    pending: &'a PendingShot,
    streamed: StreamedCopy,
) -> FinishedShot<'a> {
    let measures = streamed.measures;
    if !pending.shot.lands_as_a_record() {
        return FinishedShot::without_voice_memo(pending, ShotOutcome::CopiedFile, measures);
    }
    let copied = match pending.shot.is_photo() {
        true => copy_files_beside_a_streamed_picture(&job.context, &job.card, pending, streamed),
        false => Ok(record_copied_video(
            &job.context,
            &job.card,
            pending,
            streamed,
        )),
    };
    match copied {
        Ok(copied) => {
            let measures = copied.measures;
            let outcome = ShotOutcome::CopiedWithRecord(Box::new(copied));
            FinishedShot::without_voice_memo(pending, outcome, measures)
        }
        Err(failure) => {
            FinishedShot::without_voice_memo(pending, ShotOutcome::Failed(failure), measures)
        }
    }
}

fn copy_photo<'a>(job: &CardJob, pending: &'a PendingShot, read: PhotoBytes) -> FinishedShot<'a> {
    let readable = read
        .unread_voice_memo
        .as_ref()
        .map_or(pending, |memo| &memo.shot_without_it);
    let (outcome, measures) =
        match copy_shot(&job.context, &job.card, readable, read.read, &read.per_file) {
            Ok(copied) => {
                let measures = copied.measures;
                (ShotOutcome::CopiedWithRecord(Box::new(copied)), measures)
            }
            Err(failure) => (ShotOutcome::Failed(failure), CopyMeasures::default()),
        };
    FinishedShot {
        pending,
        outcome,
        measures,
        unread_voice_memo: read.unread_voice_memo,
    }
}

impl<'a> FinishedShot<'a> {
    fn without_voice_memo(
        pending: &'a PendingShot,
        outcome: ShotOutcome,
        measures: CopyMeasures,
    ) -> Self {
        Self {
            pending,
            outcome,
            measures,
            unread_voice_memo: None,
        }
    }
}

fn outcome_without_copying(pending: &PendingShot) -> ShotOutcome {
    match pending.check.failure() {
        Some(failure) => ShotOutcome::Failed(failure),
        None => ShotOutcome::Skipped,
    }
}

fn report_skipped_metadata(job: &CardJob, outcome: &ShotOutcome, tally: &mut Tally) {
    let ShotOutcome::CopiedWithRecord(copied) = outcome else {
        return;
    };
    for skipped in &copied.skipped_metadata {
        tally.record_skipped_metadata();
        job.emit(IngestEvent::MetadataSkipped {
            card: job.card.id(),
            name: skipped.file_name.clone(),
            reason: skipped.reason.clone(),
        });
    }
}

fn voice_memo_failure_event(card: CardId, memo: Box<UnreadVoiceMemo>) -> IngestEvent {
    IngestEvent::FileFailed {
        card,
        id: memo.id,
        name: file_name_of(&memo.source),
        error: memo.failure.to_string(),
    }
}

fn joined_event(card: CardId, pending: &PendingShot, outcome: &ShotOutcome) -> Option<IngestEvent> {
    let ShotOutcome::CopiedWithRecord(copied) = outcome else {
        return None;
    };
    copied.record.as_ref()?;
    let partner = copied.partner.clone()?;
    Some(IngestEvent::HalfJoined {
        card,
        id: pending.id,
        partner: partner.path,
        partner_is_the_cameras_jpeg: partner.is_the_cameras_jpeg,
    })
}

fn shot_event(card: CardId, pending: &PendingShot, outcome: ShotOutcome) -> Option<IngestEvent> {
    let id = pending.id;
    match outcome {
        ShotOutcome::CopiedWithRecord(copied) => match copied.record {
            Some(record) => Some(IngestEvent::FileCopied {
                card,
                record,
                preview_jpeg: copied.preview_jpeg,
            }),
            None => Some(skipped_event(card, pending)),
        },
        ShotOutcome::CopiedFile => None,
        ShotOutcome::Skipped => pending
            .shot
            .lands_as_a_record()
            .then(|| skipped_event(card, pending)),
        ShotOutcome::Failed(failure) => Some(IngestEvent::FileFailed {
            card,
            id,
            name: file_name_of(&pending.shot.primary.path),
            error: failure.to_string(),
        }),
    }
}

fn skipped_event(card: CardId, pending: &PendingShot) -> IngestEvent {
    let reason = match pending.has_missing_files() {
        true => "missing",
        false => "already ingested",
    };
    IngestEvent::FileSkipped {
        card,
        id: pending.id,
        reason: reason.to_owned(),
    }
}

fn timing_event(
    job: &CardJob,
    pending: &PendingShot,
    outcome: &ShotOutcome,
    timing: FileTiming,
) -> Option<IngestEvent> {
    let copied = matches!(
        outcome,
        ShotOutcome::CopiedWithRecord(_) | ShotOutcome::CopiedFile
    );
    (copied && job.context.settings.record_timings).then(|| IngestEvent::FileTimed {
        card: job.card.id(),
        name: file_name_of(&pending.shot.primary.path),
        timing,
    })
}

fn emit_card_listed(job: &CardJob) {
    let files = job
        .shots
        .iter()
        .filter(|pending| pending.shot.lands_as_a_record())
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
        CardOutcome::Failed => IngestEvent::CardFailed { card },
    });
}

struct Tally {
    files_total: u32,
    files_done: u32,
    bytes_total: u64,
    bytes_done: u64,
    bytes_copied: u64,
    counts: FileCounts,
    timing: FileTiming,
}

impl Tally {
    fn new(job: &CardJob) -> Self {
        Self {
            files_total: job.shots.iter().map(file_count).sum(),
            files_done: 0,
            bytes_total: total_bytes(&job.shots),
            bytes_done: 0,
            bytes_copied: 0,
            counts: FileCounts::default(),
            timing: FileTiming::default(),
        }
    }

    fn record(&mut self, pending: &PendingShot, outcome: &ShotOutcome, measures: CopyMeasures) {
        self.bytes_done += pending.shot.total_bytes();
        self.files_done += file_count(pending);
        if pending.check.failure().is_some() {
            self.counts.failed += file_count(pending);
            return;
        }
        for (file, work) in pending.shot.files().zip(&pending.work) {
            if work.is_missing {
                self.counts.missing += 1;
            }
            match (work.writes(), outcome) {
                (true, ShotOutcome::Failed(_)) => self.counts.failed += 1,
                (true, _) => {
                    self.counts.copied += 1;
                    self.bytes_copied += file.size;
                }
                (false, _) if work.is_missing => {}
                (false, _) => self.counts.already_there += 1,
            }
        }
        self.timing = self.timing + measures.timing;
        self.counts.verified_from_cache += measures.files_verified_from_cache;
    }

    fn record_skipped_metadata(&mut self) {
        self.counts.without_metadata += 1;
    }

    fn record_unread_voice_memo(&mut self) {
        self.files_done += 1;
        self.counts.failed += 1;
    }

    fn progress_event(&self, card: CardId) -> IngestEvent {
        IngestEvent::Progress {
            card,
            files_done: self.files_done,
            files_total: self.files_total,
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            counts: self.counts,
        }
    }

    fn into_summary(self, card: CardId, outcome: CardOutcome, elapsed: Duration) -> CardSummary {
        CardSummary {
            card,
            outcome,
            files_total: self.files_total,
            counts: self.counts,
            bytes_copied: self.bytes_copied,
            timing: self.timing,
            elapsed,
        }
    }
}

fn file_count(pending: &PendingShot) -> u32 {
    pending.shot.files().count() as u32
}

fn total_bytes(shots: &[PendingShot]) -> u64 {
    shots.iter().map(|pending| pending.shot.total_bytes()).sum()
}
