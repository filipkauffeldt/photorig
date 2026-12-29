use std::path::PathBuf;

use photorig_core::CardId;
use photorig_core::path::display_path;
use photorig_ingest::{Card, FileBatch, FolderEvent, IngestError, folders_overlap, watch_folder};

use super::State;
use crate::ingest::{
    CardOrigin, FailedFile, IngestMessage, IngestOrder, IngestState, Media, OrderError, SavedWatch,
    WatchProgress, WatchedFolder,
};
use crate::library::file_name;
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
        self.forget_the_watch_of(&stopped.card);
        if stopped.progress.run.is_some()
            && let Ok(engine) = self.ingest.engine()
        {
            engine.cancel_card(card);
        }
        self.survey_finished_card_if_on_the_open_sheet(card);
    }

    pub(crate) fn resume_watching(&mut self, watches: Vec<(PathBuf, SavedWatch)>) {
        if !watches.is_empty() && self.folder.members.is_empty() {
            self.read_metadata_from_files();
        }
        for (folder, watch) in watches {
            if let Err(error) = self.resume_watching_folder(folder, &watch) {
                let summary = format!("Cannot watch {}", watch.label);
                self.notices.report_problem(&summary, &error);
            }
        }
    }

    fn resume_watching_folder(
        &mut self,
        folder: PathBuf,
        watch: &SavedWatch,
    ) -> Result<(), OrderError> {
        let order = watch.order_to_resume()?;
        let card = watch.card_at(folder);
        self.read_joined_halves_as_they_arrive()?;
        self.ingest
            .start_watching(&order, std::slice::from_ref(&card))?;
        let id = card.id();
        let available = &mut self.ingest.available;
        available.add(card, Media::Folder, CardOrigin::AddedFolder);
        available.start_watching(id);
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
                self.ingest.send_batch(card, next);
            }
            FolderEvent::Incomplete(files) => folder.progress.incomplete = files,
            FolderEvent::Unavailable(reason) => {
                folder.progress.wait_for_everything_again(None);
                let summary = format!("{} unavailable", folder.card.label());
                self.notices.show_failure(Problem::new(summary, reason));
            }
            FolderEvent::Missing(path) => {
                let summary = format!("{} unavailable", file_name(&path));
                let reason = format!(
                    "{} is waiting for {}",
                    folder.card.label(),
                    display_path(&path)
                );
                folder.progress.wait_for_everything_again(Some(path));
                self.ingest.cancel_card(card);
                self.notices.show_failure(Problem::new(summary, reason));
            }
            FolderEvent::Available => folder.progress.stop_waiting(),
        }
    }
}

impl IngestState {
    pub(super) fn card_folders_to_watch(&self) -> Vec<Card> {
        self.available
            .all()
            .iter()
            .filter(|known| known.checked && known.watch)
            .map(|known| known.card.clone())
            .filter(|card| self.watched_folder(card.id()).is_none() && !self.is_copying(card.id()))
            .collect()
    }

    pub(super) fn refuse_overlapping_watches(
        &self,
        order: &IngestOrder,
        folders: &[Card],
    ) -> Result<(), OrderError> {
        let watched = self.watched.iter();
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
        folders: &[Card],
    ) -> Result<(), OrderError> {
        for card in folders {
            let serial = self.next_watch_serial();
            let post = self.inbox.post();
            let watcher = watch_folder(
                card,
                order.needed_paths(),
                self.watch_pace(),
                move |event| {
                    post.send(IngestMessage::Folder { serial, event });
                },
            )
            .map_err(OrderError::Watch)?;
            self.destination_of_card
                .insert(card.id(), order.destination.clone());
            self.watched.push(WatchedFolder {
                card: card.clone(),
                order: order.clone(),
                serial,
                watcher,
                progress: WatchProgress::default(),
            });
        }
        Ok(())
    }

    pub(super) fn end_watched_batch(&mut self, card: CardId) {
        let Some(folder) = self.watched_folder_mut(card) else {
            return;
        };
        let waiting = folder.end_batch();
        self.start_waiting_batch(card, waiting);
    }

    pub(super) fn reject_watched_batch(&mut self, card: CardId, problem: Problem) {
        let Some(folder) = self.watched_folder_mut(card) else {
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
        if let Some(folder) = self.watched_folder_mut(card) {
            folder.progress.abandon_batches();
            folder.watcher.offer_everything_again();
        }
    }

    fn start_waiting_batch(&mut self, card: CardId, waiting: Option<FileBatch>) {
        let Some(folder) = self.watched_folder_mut(card) else {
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
        let (Some(batch), Some(folder)) = (batch, self.watched_folder(card)) else {
            return;
        };
        let (order, card) = (folder.order.clone(), folder.card.clone());
        match self.engine() {
            Ok(engine) => engine.ingest_batch(order, card, batch),
            Err(error) => self.reject_watched_batch(card.id(), error.problem()),
        }
    }
}
