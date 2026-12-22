use std::collections::HashSet;
use std::path::Path;

use photorig_core::ImageId;
use rune::Tx;

use super::{BatchJobHandle, BatchJobId, HoldingWork, JobProgress, State};
use crate::library;
use crate::metadata::{OpenWanted, OpeningSeveral};

const MOST_OPENED_ON_THE_UI_THREAD: usize = 8;
const BATCH_STOPPED_NOTICE: &str = "Stopped: the folder was read again";
const BATCH_RUNNING_NOTICE: &str = "Wait for the photos in progress to finish opening";
const BATCH_CANCELLED_NOTICE: &str = "Cancelled";

type ApplyOnceOpened = Box<dyn FnOnce(&mut State, Vec<usize>, &mut Tx)>;

#[derive(Default)]
pub(super) struct BackgroundOpens {
    pub(super) selection: Option<OpeningSeveral>,
    batch: Option<BatchWaitingForOpens>,
}

struct BatchWaitingForOpens {
    job: BatchJobHandle,
    _opening: OpeningSeveral,
    waiting: HashSet<ImageId>,
    total: usize,
    targets: Vec<ImageId>,
    apply: ApplyOnceOpened,
}

impl State {
    pub(super) fn apply_once_opened(
        &mut self,
        targets: Vec<usize>,
        label: &'static str,
        transaction: &mut Tx,
        apply: impl FnOnce(&mut State, Vec<usize>, &mut Tx) + 'static,
    ) {
        if self.refuse_while_a_batch_waits_for_opens() {
            return;
        }
        let unopened = self.unopened_among(&targets);
        if self.would_lose_opens_to_a_discard(&unopened) {
            self.refuse_while_photos_are_held();
            return;
        }
        let total = unopened.len();
        let waiting = self.photo_ids_of(&unopened);
        let Some(opening) = self.open_without_blocking_beyond_a_few(&unopened) else {
            apply(self, targets, transaction);
            return;
        };
        self.background_opens.selection = None;
        let progress = JobProgress::Determinate { done: 0, total };
        self.background_opens.batch = Some(BatchWaitingForOpens {
            job: self.batch_jobs.start(label, progress, true),
            _opening: opening,
            waiting: waiting.into_iter().collect(),
            total,
            targets: self.photo_ids_of(&targets),
            apply: Box::new(apply),
        });
    }

    pub(super) fn advance_the_batch_waiting_for_opens(
        &mut self,
        arrived: &[ImageId],
        transaction: &mut Tx,
    ) -> bool {
        if arrived.is_empty() {
            return false;
        }
        let Some(batch) = &mut self.background_opens.batch else {
            return false;
        };
        let mut last_progressed = None;
        for &photo in arrived {
            if batch.waiting.remove(&photo) {
                last_progressed = Some(photo);
            }
        }
        let Some(last_progressed) = last_progressed else {
            return false;
        };
        let detail = self
            .photos
            .record_of(last_progressed)
            .map(|record| library::file_name(&record.path));
        batch.job.advance(batch.total - batch.waiting.len(), detail);
        if batch.waiting.is_empty() {
            self.apply_the_batch_whose_photos_are_open(transaction);
        }
        true
    }

    fn apply_the_batch_whose_photos_are_open(&mut self, transaction: &mut Tx) {
        let Some(batch) = self.background_opens.batch.take() else {
            return;
        };
        let mut targets = self.photos.indices_of(batch.targets.into_iter());
        targets.retain(|&index| !self.photos.placeholders().is_withdrawn(index));
        if !targets.is_empty() {
            (batch.apply)(self, targets, transaction);
        }
        batch.job.finish();
    }

    pub(super) fn stop_the_batch_cancelled_while_opening(&mut self, job: BatchJobId) {
        let is_cancelled_batch =
            (self.background_opens.batch.as_ref()).is_some_and(|batch| batch.job.id() == job);
        if is_cancelled_batch {
            self.background_opens.batch = None;
            self.notices.show_notice(BATCH_CANCELLED_NOTICE.into());
        }
    }

    pub(super) fn stop_the_batch_waiting_for_opens_of_the_old_listing(&mut self) {
        if self.background_opens.batch.is_some() {
            self.notices.show_notice(BATCH_STOPPED_NOTICE.into());
        }
        self.background_opens = BackgroundOpens::default();
    }

    // Forgetting what was read of any photo drops every open on its way.
    pub(super) fn open_again_what_is_awaited(&mut self, transaction: &mut Tx) {
        self.open_summarized_selection();
        self.restart_the_batch_waiting_for_opens(transaction);
    }

    fn restart_the_batch_waiting_for_opens(&mut self, transaction: &mut Tx) {
        let Some(mut batch) = self.background_opens.batch.take() else {
            return;
        };
        let targets = self.photos.indices_of(batch.targets.iter().copied());
        let unopened = self.unopened_among(&targets);
        let done = batch.total - batch.waiting.len();
        batch.waiting = self.photo_ids_of(&unopened).into_iter().collect();
        batch.total = done + batch.waiting.len();
        batch.job.resize(batch.total);
        match self.open_without_blocking_beyond_a_few(&unopened) {
            Some(opening) => {
                batch._opening = opening;
                self.background_opens.batch = Some(batch);
            }
            None => {
                self.background_opens.batch = Some(batch);
                self.apply_the_batch_whose_photos_are_open(transaction);
            }
        }
    }

    // Reading the discarded photos again drops the opens on their way, and a batch counting on
    // them would wait for ever.
    fn would_lose_opens_to_a_discard(&self, unopened: &[usize]) -> bool {
        self.holds.work() == Some(HoldingWork::Discard)
            && unopened.len() > MOST_OPENED_ON_THE_UI_THREAD
    }

    pub(super) fn refuse_while_a_batch_waits_for_opens(&mut self) -> bool {
        let refused = self.background_opens.batch.is_some();
        if refused {
            self.notices.show_notice(BATCH_RUNNING_NOTICE.into());
        }
        refused
    }

    pub(super) fn open_without_blocking_beyond_a_few(
        &mut self,
        unopened: &[usize],
    ) -> Option<OpeningSeveral> {
        let beyond_a_few = unopened.len() > MOST_OPENED_ON_THE_UI_THREAD;
        let opening = match beyond_a_few && self.reads_in_the_background() {
            true => self.start_opening_in_background(unopened),
            false => None,
        };
        if opening.is_none() {
            for &index in unopened {
                self.open_fields_of(index);
            }
        }
        opening
    }

    pub(super) fn unopened_among(&self, targets: &[usize]) -> Vec<usize> {
        targets
            .iter()
            .copied()
            .filter(|&index| !self.photos.placeholders().contains(index))
            .filter(|&index| {
                let record = self.photos.record(index);
                record.is_some_and(|record| !self.metadata.is_open(record.id))
            })
            .collect()
    }

    fn photo_ids_of(&self, indices: &[usize]) -> Vec<ImageId> {
        let records = indices
            .iter()
            .filter_map(|&index| self.photos.record(index));
        records.map(|record| record.id).collect()
    }

    fn start_opening_in_background(&mut self, unopened: &[usize]) -> Option<OpeningSeveral> {
        let wanted = unopened
            .iter()
            .filter_map(|&index| self.photos.record(index))
            .map(|record| OpenWanted {
                photo: record.id,
                path: record.path.clone(),
                companion: record.companion_with_own_metadata().map(Path::to_owned),
            })
            .collect();
        self.metadata.open_several_in_background(wanted)
    }
}
