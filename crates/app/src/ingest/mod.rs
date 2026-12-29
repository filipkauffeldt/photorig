mod arrivals;
mod available;
mod eject;
mod engine;
mod estimate;
mod free_space;
mod inbox;
mod landing;
mod media;
mod metadata_writer;
mod name_codes;
mod options;
mod order;
mod runs;
mod saved_watch;
mod timing_log;
mod watch;
mod watched_folder;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use photorig_core::CardId;
use photorig_ingest::{CardWatcher, IngestHistory, WatchPace};
use rune::{TextEdit, Waker};

use crate::metadata::JoinReader;
use crate::problem::Problem;
use crate::state::State;

pub(crate) use arrivals::{Arrival, ArrivalKey, ArrivalState, Arrivals};
pub(crate) use available::{AvailableCard, AvailableCards, CardOrigin};
pub(crate) use eject::{EjectError, eject_card};
#[cfg(test)]
pub(crate) use engine::WriterWrapper;
pub(crate) use estimate::{AmountToCopy, amount_to_copy};
#[cfg(test)]
pub(crate) use free_space::FreeSpaceReading;
pub(crate) use free_space::{free_space_note, measure_free_space_in_background};
pub(crate) use inbox::{Inbox, IngestMessage, ReadOnArrival};
pub(crate) use landing::first_file_landing_line;
pub(crate) use media::{Media, media_mounted_at};
pub(crate) use options::{IngestFileTypes, IngestLocks, IngestOptions};
pub(crate) use order::{IngestOrder, OrderError};
pub(crate) use runs::{
    CardProgress, CardRun, CardStatus, FailedFile, problem_details_of, summary_of,
};
pub(crate) use saved_watch::SavedWatch;
pub(crate) use timing_log::TimingLog;
pub(crate) use watched_folder::{WatchProgress, WatchedFolder};

const UNHURRIED_ENOUGH_FOR_A_TEST: WatchPace = WatchPace {
    poll_every: Duration::from_millis(5),
    steady_for: Duration::ZERO,
    incomplete_after: Duration::ZERO,
};

pub(crate) struct IngestForm {
    pub(crate) folder_template: TextEdit,
    pub(crate) file_name_template: TextEdit,
}

impl Default for IngestForm {
    fn default() -> Self {
        Self {
            folder_template: TextEdit::new(""),
            file_name_template: TextEdit::new(""),
        }
    }
}

#[derive(Default)]
pub(crate) struct IngestState {
    pub(crate) options: IngestOptions,
    pub(crate) available: AvailableCards,
    pub(crate) form: IngestForm,
    pub(crate) runs: Vec<CardRun>,
    pub(crate) watched: Vec<WatchedFolder>,
    last_watch_serial: u64,
    pub(crate) arrivals: Arrivals,
    pub(crate) record_of_arrival: HashMap<ArrivalKey, usize>,
    pub(crate) destination_of_card: HashMap<CardId, PathBuf>,
    pub(crate) ejecting: HashSet<CardId>,
    pub(crate) free_space: HashMap<PathBuf, u64>,
    pub(crate) problem: Option<Problem>,
    pub(crate) watches_volumes: bool,
    pub(crate) inbox: Inbox,
    session_order: Option<IngestOrder>,
    pub(crate) timing_log: TimingLog,
    ledger: Option<PathBuf>,
    engine: Option<engine::Engine>,
    watcher: Option<CardWatcher>,
    #[cfg(test)]
    pub(crate) writer_wrapper_for_tests: Option<WriterWrapper>,
    #[cfg(test)]
    pub(crate) free_space_reading_for_tests: Option<FreeSpaceReading>,
}

impl IngestState {
    pub(crate) fn use_ledger(&mut self, ledger: Option<PathBuf>) {
        self.ledger = ledger;
    }

    pub(crate) fn history(&self) -> Option<IngestHistory> {
        Some(IngestHistory {
            ledger_path: self.ledger.clone()?,
            destination: self.options.destination.clone()?,
            backup: self.options.backup.clone(),
        })
    }

    pub(crate) fn sources_to_copy(&self) -> impl Iterator<Item = &AvailableCard> {
        self.available
            .all()
            .iter()
            .filter(|known| known.checked && !known.watch && !self.is_copying(known.card.id()))
    }

    pub(crate) fn watched_folder(&self, card: CardId) -> Option<&WatchedFolder> {
        self.watched.iter().find(|folder| folder.card.id() == card)
    }

    pub(crate) fn watched_folder_mut(&mut self, card: CardId) -> Option<&mut WatchedFolder> {
        self.watched
            .iter_mut()
            .find(|folder| folder.card.id() == card)
    }

    pub(crate) fn next_watch_serial(&mut self) -> u64 {
        self.last_watch_serial += 1;
        self.last_watch_serial
    }

    pub(crate) fn watch_pace(&self) -> WatchPace {
        match cfg!(test) {
            true => UNHURRIED_ENOUGH_FOR_A_TEST,
            false => WatchPace::default(),
        }
    }

    pub(crate) fn record_free_space(&mut self, folder: PathBuf, available: Option<u64>) {
        match available {
            Some(bytes) => self.free_space.insert(folder, bytes),
            None => self.free_space.remove(&folder),
        };
    }

    pub(crate) fn free_space_reading(&self) -> free_space::FreeSpaceReading {
        #[cfg(test)]
        if let Some(reading) = &self.free_space_reading_for_tests {
            return reading.clone();
        }
        free_space::free_space_on_disk()
    }

    pub(crate) fn use_timing_log_folder(&mut self, folder: Option<PathBuf>) {
        self.timing_log = TimingLog::in_folder(folder);
    }

    pub(crate) fn wake_through(&mut self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    pub(crate) fn unbind_arrivals(&mut self) {
        self.record_of_arrival.clear();
    }

    pub(crate) fn is_copying(&self, card: CardId) -> bool {
        self.runs
            .iter()
            .any(|run| run.card == card && run.is_copying())
    }

    pub(crate) fn cards_are_idle(&self) -> bool {
        self.runs.iter().all(|run| !run.is_copying())
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.cards_are_idle()
            && self
                .watched
                .iter()
                .all(|folder| folder.progress.run.is_none())
    }

    pub(crate) fn running_order(&self) -> Option<&IngestOrder> {
        self.session_order
            .as_ref()
            .filter(|_| !self.cards_are_idle())
    }

    pub(crate) fn remember_session_order(&mut self, order: IngestOrder) {
        self.session_order = Some(order);
    }

    // A watched folder's batch wins over the summary of the same folder ingested earlier.
    pub(crate) fn run_mut(&mut self, card: CardId) -> Option<&mut CardRun> {
        let batch = self
            .watched
            .iter_mut()
            .filter_map(|folder| folder.progress.run.as_mut())
            .find(|run| run.card == card);
        batch.or_else(|| self.runs.iter_mut().find(|run| run.card == card))
    }

    pub(crate) fn watch_volumes_once(&mut self) {
        if !self.watches_volumes || self.watcher.is_some() {
            return;
        }
        match watch::watch_volumes(self.inbox.post()) {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(error) => eprintln!("card detection: {}", crate::error::describe(&error)),
        }
    }

    pub(crate) fn engine(&mut self) -> Result<&engine::Engine, OrderError> {
        let ledger = self.ledger.clone().ok_or(OrderError::NoLedger)?;
        if self.engine.is_none() {
            let wrapper = self.writer_wrapper();
            let started = engine::Engine::start(self.inbox.post(), ledger, wrapper)
                .map_err(OrderError::Engine)?;
            self.engine = Some(started);
        }
        Ok(self.engine.as_ref().expect("the engine was just started"))
    }

    pub(crate) fn cancel_card(&mut self, card: CardId) {
        let Some(run) = self.run_mut(card).filter(|run| run.is_copying()) else {
            return;
        };
        run.cancel_requested = true;
        if let Some(engine) = &self.engine {
            engine.cancel_card(card);
        }
    }

    pub(crate) fn read_joined_halves_with(&self, reader: impl FnOnce() -> JoinReader) {
        if let Some(engine) = &self.engine {
            engine.read_joined_halves_with(reader());
        }
    }

    pub(crate) fn retire_finished_sessions(&self) {
        if let Some(engine) = &self.engine {
            engine.retire_finished_sessions();
        }
    }

    fn writer_wrapper(&mut self) -> engine::WriterWrapper {
        #[cfg(test)]
        if let Some(wrapper) = self.writer_wrapper_for_tests.take() {
            return wrapper;
        }
        Box::new(|writer| writer)
    }
}

pub(crate) fn open_ingest(state: &mut State) -> bool {
    state.open_ingest_sheet();
    true
}

pub(crate) fn cards_in_progress(runs: &[CardRun]) -> Vec<CardProgress> {
    let now = Instant::now();
    runs.iter().map(|run| run.progress(now)).collect()
}
