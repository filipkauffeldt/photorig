use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{self, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread::{self, JoinHandle};

use photorig_core::{CardId, ImageId, IngestEvent};
use photorig_preview::THUMBNAIL_EDGE;
use xxhash_rust::xxh3::xxh3_64;

use crate::card_job::{Cancellation, CardJob, CardSummary, ingest_card};
use crate::card_slots::CardSlots;
use crate::claim::ReservedStems;
use crate::copy::{CopyContext, CopySettings, PendingShot};
use crate::filters::IngestFilters;
use crate::folder_watch::FileBatch;
use crate::ledger::{FileKey, Ledger, ShotToEnlist};
use crate::listing::{Shot, group_into_shots, list_shots_in_filename_order};
use crate::naming::NameCodes;
use crate::overlap::folders_overlap;
use crate::presence::{CopyCheck, FileWork, ShotCheck};
use crate::read_back::Verification;
use crate::{Card, IngestError, Layout, MetadataWriter};

pub const MAX_CONCURRENT_CARDS: usize = 5;

pub struct IngestPlan {
    pub destination: PathBuf,
    pub backup: Option<PathBuf>,
    pub layout: Layout,
    pub name_codes: Option<Box<NameCodes<'static>>>,
    pub verify: bool,
    pub ledger_path: PathBuf,
    pub first_sequence_number: Option<u32>,
    pub preview_long_edge: u32,
    pub metadata: Option<MetadataWriter>,
    pub filters: IngestFilters,
    pub record_timings: bool,
}

impl IngestPlan {
    pub fn new(destination: PathBuf, ledger_path: PathBuf) -> Self {
        Self {
            destination,
            backup: None,
            layout: Layout::default(),
            name_codes: None,
            verify: false,
            ledger_path,
            first_sequence_number: None,
            preview_long_edge: THUMBNAIL_EDGE,
            metadata: None,
            filters: IngestFilters::default(),
            record_timings: false,
        }
    }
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
    requested_sequence_number: Option<u32>,
    workers: Vec<CardWorker>,
}

struct CardWorker {
    card: CardId,
    cancelled: Arc<AtomicBool>,
    thread: JoinHandle<CardSummary>,
}

impl IngestSession {
    pub fn start(plan: IngestPlan, events: SyncSender<IngestEvent>) -> Result<Self, IngestError> {
        let verification = Verification::when(plan.verify);
        Self::start_verifying(plan, events, verification)
    }

    fn start_verifying(
        plan: IngestPlan,
        events: SyncSender<IngestEvent>,
        verification: Verification,
    ) -> Result<Self, IngestError> {
        let roots = destination_roots(&plan)?;
        let ledger = Ledger::open(&plan.ledger_path, &roots[0])?;
        let settings = CopySettings {
            roots,
            layout: plan.layout,
            name_codes: plan.name_codes,
            verification,
            metadata: plan.metadata,
            preview_long_edge: plan.preview_long_edge,
            filters: plan.filters,
            record_timings: plan.record_timings,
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
            requested_sequence_number: plan.first_sequence_number,
            workers: Vec::new(),
        })
    }

    pub fn add_cards(&mut self, cards: Vec<Card>) -> Vec<RejectedCard> {
        let mut rejected = Vec::new();
        let filters = &self.context.settings.filters;
        for (card, listing) in list_cards_in_parallel(cards, filters) {
            match contain_enlisting(|| listing.and_then(|kept| self.enlist_card(&card, kept))) {
                Ok(pending_shots) => self.start_card_worker(card, pending_shots),
                Err(reason) => rejected.push(RejectedCard { card, reason }),
            }
        }
        rejected
    }

    /// Ingests files a watched folder has finished, as a run of their own.
    pub fn add_batch(&mut self, card: Card, batch: FileBatch) -> Option<RejectedCard> {
        match contain_enlisting(|| self.enlist_batch(&card, batch)) {
            Ok(pending_shots) => {
                self.start_card_worker(card, pending_shots);
                None
            }
            Err(reason) => Some(RejectedCard { card, reason }),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn cancel_card(&self, card: CardId) {
        for worker in self.workers.iter().filter(|worker| worker.card == card) {
            worker.cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub fn finish(self) -> Vec<CardSummary> {
        self.workers
            .into_iter()
            .map(|worker| {
                worker
                    .thread
                    .join()
                    .expect("card workers contain their panics")
            })
            .collect()
    }

    fn enlist_card(
        &mut self,
        card: &Card,
        kept_shots: Vec<Shot>,
    ) -> Result<Vec<PendingShot>, IngestError> {
        self.reject_running_card(card.id())?;
        reject_destination_on_card(&self.context.settings.roots, card)?;
        let filters = self.context.settings.filters;
        crate::filters::reject_unreadable_locks(card.root(), &filters)?;
        self.enlist_shots(card, kept_shots, &filters)
    }

    fn enlist_batch(
        &mut self,
        card: &Card,
        batch: FileBatch,
    ) -> Result<Vec<PendingShot>, IngestError> {
        self.reject_running_card(card.id())?;
        reject_overlapping_watch(&self.context.settings.roots, card)?;
        let mut filters = self.context.settings.filters;
        // Only what was there when watching began may bring back a file removed since.
        filters.copy_missing &= batch.restores_missing;
        crate::filters::reject_unreadable_locks(card.root(), &filters)?;
        let kept_shots = filters.keep_shots(group_into_shots(batch.files));
        self.enlist_shots(card, kept_shots, &filters)
    }

    fn enlist_shots(
        &mut self,
        card: &Card,
        kept_shots: Vec<Shot>,
        filters: &IngestFilters,
    ) -> Result<Vec<PendingShot>, IngestError> {
        let shots_to_enlist: Vec<ShotToEnlist> = kept_shots
            .iter()
            .map(|shot| ShotToEnlist {
                keys: file_keys(card, shot),
                takes_sequence_number: shot.primary.kind.takes_template_name(),
            })
            .collect();
        let sequence_numbers = self
            .context
            .ledger
            .enlist_shots(&shots_to_enlist, &mut self.requested_sequence_number)?;
        let keys: Vec<Vec<FileKey>> = shots_to_enlist
            .into_iter()
            .map(|to_enlist| to_enlist.keys)
            .collect();
        let checks = self.check_what_is_already_there(&kept_shots, &keys, filters)?;
        Ok(pending_shots(
            kept_shots,
            keys,
            sequence_numbers,
            checks,
            filters,
        ))
    }

    fn check_what_is_already_there(
        &self,
        shots: &[Shot],
        keys: &[Vec<FileKey>],
        filters: &IngestFilters,
    ) -> Result<Vec<ShotCheck>, IngestError> {
        if !filters.skip_ingested {
            return Ok(keys
                .iter()
                .map(|keys| ShotCheck::unchecked(keys.len()))
                .collect());
        }
        let mut copy_check = CopyCheck::new(&self.context.ledger, &self.context.settings.roots);
        shots
            .iter()
            .zip(keys)
            .map(|(shot, keys)| copy_check.check(shot, keys))
            .collect()
    }

    fn reject_running_card(&self, card: CardId) -> Result<(), IngestError> {
        let is_running = self
            .workers
            .iter()
            .any(|worker| worker.card == card && !worker.thread.is_finished());
        if is_running {
            return Err(IngestError::CardAlreadyRunning);
        }
        Ok(())
    }

    fn start_card_worker(&mut self, card: Card, shots: Vec<PendingShot>) {
        let id = card.id();
        let cancelled = Arc::new(AtomicBool::new(false));
        let job = CardJob {
            card,
            shots,
            context: Arc::clone(&self.context),
            events: self.events.clone(),
            slots: Arc::clone(&self.slots),
            cancellation: Cancellation {
                of_the_session: Arc::clone(&self.cancelled),
                of_this_card: Arc::clone(&cancelled),
            },
        };
        self.workers.push(CardWorker {
            card: id,
            cancelled,
            thread: thread::spawn(move || ingest_card(job)),
        });
    }
}

fn contain_enlisting(
    enlist: impl FnOnce() -> Result<Vec<PendingShot>, IngestError>,
) -> Result<Vec<PendingShot>, IngestError> {
    catch_unwind(AssertUnwindSafe(enlist)).unwrap_or(Err(IngestError::StoppedUnexpectedly))
}

// Filtering may read every photo for its rating, so each card does it on its own thread.
fn list_cards_in_parallel(
    cards: Vec<Card>,
    filters: &IngestFilters,
) -> Vec<(Card, Result<Vec<Shot>, IngestError>)> {
    let listings: Vec<_> = thread::scope(|scope| {
        let listers: Vec<_> = cards
            .iter()
            .map(|card| {
                scope.spawn(|| {
                    list_shots_in_filename_order(card.root()).map(|shots| filters.keep_shots(shots))
                })
            })
            .collect();
        listers
            .into_iter()
            .map(|lister| {
                lister
                    .join()
                    .unwrap_or(Err(IngestError::StoppedUnexpectedly))
            })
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

pub(crate) fn resolved_path(folder: &Path) -> Result<PathBuf, IngestError> {
    let absolute = path::absolute(folder).map_err(|source| IngestError::WriteDestination {
        path: folder.to_owned(),
        source,
    })?;
    let resolved = absolute
        .ancestors()
        .find_map(|ancestor| {
            let real_ancestor = photorig_core::path::canonicalize(ancestor).ok()?;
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

fn reject_overlapping_watch(roots: &[PathBuf], card: &Card) -> Result<(), IngestError> {
    match roots.iter().find(|root| folders_overlap(root, card.root())) {
        Some(root) => Err(IngestError::WatchOverlaps {
            destination: root.clone(),
            watched: card.root().to_owned(),
        }),
        None => Ok(()),
    }
}

fn pending_shots(
    shots: Vec<Shot>,
    keys: Vec<Vec<FileKey>>,
    sequence_numbers: Vec<u32>,
    checks: Vec<ShotCheck>,
    filters: &IngestFilters,
) -> Vec<PendingShot> {
    let work_for = |check: &ShotCheck| {
        check
            .files
            .iter()
            .map(|file| FileWork::of(file.standing, filters))
            .collect()
    };
    shots
        .into_iter()
        .zip(keys)
        .zip(sequence_numbers)
        .zip(checks)
        .map(|(((shot, keys), sequence_number), check)| PendingShot {
            id: image_id(&keys[0]),
            shot,
            keys,
            sequence_number,
            work: work_for(&check),
            check,
        })
        .collect()
}

pub(crate) fn file_keys(card: &Card, shot: &Shot) -> Vec<FileKey> {
    shot.files()
        .map(|file| FileKey::new(card.identity(), file))
        .collect()
}

pub(crate) fn image_id(primary_key: &FileKey) -> ImageId {
    ImageId(xxh3_64(primary_key.fingerprint().as_bytes()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::mpsc;
    use std::thread;

    use super::*;
    use crate::read_back::open_through_the_cache;

    fn card_with_a_pair_and_a_clip(root: &Path) -> Card {
        let folder = root.join("card/DCIM/100NCZ_6");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("_DSC0001.NEF"), vec![1; 100_000]).unwrap();
        fs::write(folder.join("_DSC0001.JPG"), vec![3; 1_000]).unwrap();
        fs::write(folder.join("_DSC0002.MOV"), vec![2; 300_000]).unwrap();
        Card::open(&root.join("card")).unwrap()
    }

    fn files_verified_from_cache_when(
        verify: bool,
        verification: Verification,
        with_backup: bool,
    ) -> u32 {
        let root = tempfile::tempdir().unwrap();
        let card = card_with_a_pair_and_a_clip(root.path());
        let plan = IngestPlan {
            verify,
            backup: with_backup.then(|| root.path().join("backup")),
            ..IngestPlan::new(
                root.path().join("destination"),
                root.path().join("ledger.sqlite"),
            )
        };
        let (sender, receiver) = mpsc::sync_channel(0);
        let collector = thread::spawn(move || receiver.into_iter().count());
        let mut session = IngestSession::start_verifying(plan, sender, verification).unwrap();
        assert!(session.add_cards(vec![card]).is_empty());
        let summaries = session.finish();
        collector.join().unwrap();
        assert_eq!(summaries[0].counts.copied, 3);
        summaries[0].counts.verified_from_cache
    }

    #[test]
    fn a_verified_run_counts_no_file_when_the_cache_was_bypassed() {
        let verification = Verification::when(true);

        assert_eq!(files_verified_from_cache_when(true, verification, false), 0);
    }

    #[test]
    fn counts_each_copied_file_whose_cache_bypass_was_refused() {
        let verification = Verification::ReadBack(open_through_the_cache);

        assert_eq!(files_verified_from_cache_when(true, verification, false), 3);
    }

    #[test]
    fn a_file_copied_to_a_backup_too_is_counted_once() {
        let verification = Verification::ReadBack(open_through_the_cache);

        assert_eq!(files_verified_from_cache_when(true, verification, true), 3);
    }

    #[test]
    fn a_run_without_verification_counts_no_file() {
        assert_eq!(
            files_verified_from_cache_when(false, Verification::Skipped, false),
            0
        );
    }
}
