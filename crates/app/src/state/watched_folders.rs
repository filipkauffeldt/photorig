use std::path::PathBuf;

use photorig_core::CardId;
use photorig_ingest::{Card, FileBatch, FolderEvent, IngestError, folders_overlap, watch_folder};

use super::State;
use crate::ingest::{
    FailedFile, IngestMessage, IngestOrder, OrderError, WatchProgress, WatchedFolder,
};
use crate::problem::Problem;

impl State {
    pub(crate) fn toggle_watch(&mut self, card: CardId) {
        match self.ingest.watched_folder(card) {
            Some(_) => self.stop_watching(card),
            None => self.ingest.available.toggle_watch(card),
        }
    }

    pub(crate) fn stop_watching(&mut self, card: CardId) {
        self.ingest.available.stop_watching(card);
        let Some(position) = self
            .ingest
            .watched
            .iter()
            .position(|folder| folder.card.id() == card)
        else {
            return;
        };
        let stopped = self.ingest.watched.remove(position);
        if stopped.progress.run.is_some()
            && let Ok(engine) = self.ingest.engine()
        {
            engine.cancel_card(card);
        }
        self.survey_finished_card_if_on_the_open_sheet(card);
    }

    pub(super) fn card_folders_to_watch(&self) -> Vec<Card> {
        self.ingest
            .available
            .all()
            .iter()
            .filter(|known| known.checked && known.watch)
            .map(|known| known.card.clone())
            .filter(|card| {
                self.ingest.watched_folder(card.id()).is_none()
                    && !self.ingest.is_copying(card.id())
            })
            .collect()
    }

    pub(super) fn refuse_overlapping_watches(
        &self,
        order: &IngestOrder,
        folders: &[Card],
    ) -> Result<(), OrderError> {
        let watched = self.ingest.watched.iter();
        let orders = watched.clone().map(|folder| &folder.order).chain([order]);
        let written_into: Vec<&PathBuf> = orders
            .flat_map(|order| std::iter::once(&order.destination).chain(&order.backup))
            .collect();
        for card in watched.map(|folder| &folder.card).chain(folders) {
            let overlapping = written_into
                .iter()
                .find(|written| folders_overlap(written, card.root()));
            if let Some(&destination) = overlapping {
                return Err(OrderError::WatchOverlaps(IngestError::WatchOverlaps {
                    destination: destination.clone(),
                    watched: card.root().to_owned(),
                }));
            }
        }
        Ok(())
    }

    pub(super) fn start_watching(
        &mut self,
        order: &IngestOrder,
        folders: Vec<Card>,
    ) -> Result<(), OrderError> {
        let mut order = order.clone();
        order.filters.skip_ingested = true;
        for card in folders {
            let serial = self.ingest.next_watch_serial();
            let post = self.ingest.inbox.post();
            let watcher = watch_folder(&card, self.ingest.watch_pace(), move |event| {
                post.send(IngestMessage::Folder { serial, event });
            })
            .map_err(OrderError::Watch)?;
            self.ingest
                .destination_of_card
                .insert(card.id(), order.destination.clone());
            self.ingest.watched.push(WatchedFolder {
                card,
                order: order.clone(),
                serial,
                watcher,
                progress: WatchProgress::default(),
            });
        }
        Ok(())
    }

    pub(super) fn apply_folder_event(&mut self, serial: u64, event: FolderEvent) {
        let Some(folder) = self
            .ingest
            .watched
            .iter_mut()
            .find(|folder| folder.serial == serial)
        else {
            return;
        };
        let card = folder.card.id();
        match event {
            FolderEvent::Ready(batch) => {
                let next = folder
                    .progress
                    .batch_to_start(card, folder.card.label(), batch);
                self.send_batch(card, next);
            }
            FolderEvent::Incomplete(files) => folder.progress.incomplete = files,
            FolderEvent::Unavailable(reason) => {
                folder.progress.is_waiting = true;
                let summary = format!("{} unavailable", folder.card.label());
                self.notices.show_failure(Problem::new(summary, reason));
            }
            FolderEvent::Available => folder.progress.is_waiting = false,
        }
    }

    pub(super) fn end_watched_batch(&mut self, card: CardId) {
        let Some(folder) = self.ingest.watched_folder_mut(card) else {
            return;
        };
        let waiting = folder.progress.end_batch();
        self.start_waiting_batch(card, waiting);
    }

    pub(super) fn reject_watched_batch(&mut self, card: CardId, problem: Problem) {
        let Some(folder) = self.ingest.watched_folder_mut(card) else {
            return;
        };
        let waiting = folder.progress.reject_batch(FailedFile {
            name: folder.card.label().to_owned(),
            reason: problem.detail.unwrap_or(problem.summary),
            copied_anyway: false,
        });
        self.start_waiting_batch(card, waiting);
    }

    pub(super) fn offer_watched_files_again(&mut self, card: CardId) {
        if let Some(folder) = self.ingest.watched_folder_mut(card) {
            folder.progress.abandon_batches();
            folder.watcher.offer_everything_again();
        }
    }

    fn start_waiting_batch(&mut self, card: CardId, waiting: Option<FileBatch>) {
        let Some(folder) = self.ingest.watched_folder_mut(card) else {
            return;
        };
        let next = waiting.and_then(|batch| {
            folder
                .progress
                .batch_to_start(card, folder.card.label(), batch)
        });
        self.send_batch(card, next);
    }

    fn send_batch(&mut self, card: CardId, batch: Option<FileBatch>) {
        let (Some(batch), Some(folder)) = (batch, self.ingest.watched_folder(card)) else {
            return;
        };
        let (order, card) = (folder.order.clone(), folder.card.clone());
        match self.ingest.engine() {
            Ok(engine) => engine.ingest_batch(order, card, batch),
            Err(error) => self.reject_watched_batch(card.id(), error.problem()),
        }
    }
}
