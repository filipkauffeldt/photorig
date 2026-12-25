use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SendError, Sender};

use photorig_core::{CardId, IngestEvent};
use photorig_ingest::{
    Card, FileBatch, FileForMetadata, IngestError, IngestSession, MetadataOutput, MetadataWriter,
    RejectedCard,
};
use photorig_meta::{CodeReplacementSet, MetadataTemplate};

use super::inbox::{IngestMessage, Post, ReadOnArrival};
use super::metadata_writer::{apply_template_to_file, write_in_camera_rating_to_file};
use super::name_codes::hot_code_in_a_name;
use super::order::{IngestOrder, OrderError, load_codes};
use crate::contained_panic::{StoppedUnexpectedly, contain_a_panic};
use crate::error::{AppError, describe};
use crate::facts::read_camera_crop;
use crate::metadata::{HalvesRead, JoinReader};
use crate::problem::Problem;

const EVENT_QUEUE_LENGTH: usize = 64;

pub(crate) type WriterWrapper = Box<dyn Fn(MetadataWriter) -> MetadataWriter + Send>;

enum Command {
    ReadJoinedHalvesWith(JoinReader),
    Start {
        order: IngestOrder,
        cards: Vec<Card>,
    },
    StartBatch {
        order: IngestOrder,
        card: Card,
        batch: FileBatch,
    },
    CancelCard(CardId),
    Retire,
}

pub(crate) struct Engine {
    commands: Sender<Command>,
    post: Post,
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Order(#[from] OrderError),
    #[error(transparent)]
    Ingest(#[from] IngestError),
    #[error("cannot start a worker thread")]
    SpawnThread(#[from] std::io::Error),
    #[error(transparent)]
    Stopped(#[from] StoppedUnexpectedly),
}

struct Driver {
    post: Post,
    ledger: PathBuf,
    wrap_writer: WriterWrapper,
    sessions: Vec<(IngestOrder, IngestSession)>,
    join_reader: Option<JoinReader>,
}

impl Engine {
    pub(crate) fn start(
        post: Post,
        ledger: PathBuf,
        wrap_writer: WriterWrapper,
    ) -> Result<Self, AppError> {
        let (commands, received) = mpsc::channel();
        let driver = Driver {
            post: post.clone(),
            ledger,
            wrap_writer,
            sessions: Vec::new(),
            join_reader: None,
        };
        std::thread::Builder::new()
            .name("ingest".into())
            .spawn(move || driver.run(received))
            .map_err(|source| AppError::SpawnWorkerThread { source })?;
        Ok(Self { commands, post })
    }

    pub(crate) fn read_joined_halves_with(&self, read: JoinReader) {
        self.send(Command::ReadJoinedHalvesWith(read));
    }

    pub(crate) fn ingest(&self, order: IngestOrder, cards: Vec<Card>) {
        self.send(Command::Start { order, cards });
    }

    pub(crate) fn ingest_batch(&self, order: IngestOrder, card: Card, batch: FileBatch) {
        self.send(Command::StartBatch { order, card, batch });
    }

    pub(crate) fn cancel_card(&self, card: CardId) {
        self.send(Command::CancelCard(card));
    }

    pub(crate) fn retire_finished_sessions(&self) {
        self.send(Command::Retire);
    }

    fn send(&self, command: Command) {
        let Err(SendError(unsent)) = self.commands.send(command) else {
            return;
        };
        let cards = match unsent {
            Command::Start { cards, .. } => cards.iter().map(Card::id).collect(),
            Command::StartBatch { card, .. } => vec![card.id()],
            Command::ReadJoinedHalvesWith(_) | Command::CancelCard(_) | Command::Retire => return,
        };
        report_not_started(&self.post, cards, &StoppedUnexpectedly.into());
    }
}

impl Driver {
    fn run(mut self, commands: Receiver<Command>) {
        for command in commands {
            match command {
                Command::ReadJoinedHalvesWith(read) => self.join_reader = Some(read),
                Command::Start { order, cards } => self.start_cards(order, cards),
                Command::StartBatch { order, card, batch } => self.start_batch(order, card, batch),
                Command::CancelCard(card) => self.cancel_card(card),
                Command::Retire => self.finish_every_session(),
            }
        }
    }

    // Each card contains its own panics, so one that gets here came before any card started.
    fn start_cards(&mut self, order: IngestOrder, cards: Vec<Card>) {
        let ids = cards.iter().map(Card::id).collect();
        self.report_unless_started(ids, |driver| driver.add_cards(order, cards));
    }

    fn start_batch(&mut self, order: IngestOrder, card: Card, batch: FileBatch) {
        let ids = vec![card.id()];
        self.report_unless_started(ids, |driver| driver.add_batch(order, card, batch));
    }

    fn report_unless_started(
        &mut self,
        cards: Vec<CardId>,
        start: impl FnOnce(&mut Self) -> Result<(), StartError>,
    ) {
        let started = contain_a_panic(|| start(self))
            .map_err(StartError::from)
            .flatten();
        if let Err(error) = started {
            report_not_started(&self.post, cards, &error);
        }
    }

    fn add_cards(&mut self, order: IngestOrder, cards: Vec<Card>) -> Result<(), StartError> {
        let rejected = self.session_for(order)?.add_cards(cards);
        self.report_rejected(rejected);
        Ok(())
    }

    fn add_batch(
        &mut self,
        order: IngestOrder,
        card: Card,
        batch: FileBatch,
    ) -> Result<(), StartError> {
        let rejected = self.session_for(order)?.add_batch(card, batch);
        self.report_rejected(rejected);
        Ok(())
    }

    fn report_rejected(&self, rejected: impl IntoIterator<Item = RejectedCard>) {
        for rejected in rejected {
            self.post.send(IngestMessage::CardRejected {
                card: rejected.card.id(),
                problem: rejection_problem(&rejected.reason),
            });
        }
    }

    fn session_for(&mut self, order: IngestOrder) -> Result<&mut IngestSession, StartError> {
        let known = self.sessions.iter().position(|(known, _)| *known == order);
        let position = match known {
            Some(position) => position,
            None => {
                let session = self.start_session(&order)?;
                self.sessions.push((order, session));
                self.sessions.len() - 1
            }
        };
        Ok(&mut self.sessions[position].1)
    }

    fn start_session(&self, order: &IngestOrder) -> Result<IngestSession, StartError> {
        let mut plan = order.plan(&self.ledger)?;
        let template = order.load_metadata_template()?;
        let codes = codes_of(order);
        plan.metadata = Some((self.wrap_writer)(writer_applying(template, codes.clone())));
        plan.name_codes = Some(Box::new(move |name, file| {
            hot_code_in_a_name(&codes, name, file)
        }));
        let (events, received) = mpsc::sync_channel(EVENT_QUEUE_LENGTH);
        let post = self.post.clone();
        let read = self.join_reader.clone();
        std::thread::Builder::new()
            .name("ingest-events".into())
            .spawn(move || forward_reading_the_joined_halves(received, &post, read.as_ref()))?;
        Ok(IngestSession::start(plan, events)?)
    }

    fn cancel_card(&self, card: CardId) {
        for (_, session) in &self.sessions {
            session.cancel_card(card);
        }
    }

    fn finish_every_session(&mut self) {
        for (_, session) in self.sessions.drain(..) {
            session.finish();
        }
    }
}

// Read here, so that the UI thread only has to merge when a file lands.
fn forward_reading_the_joined_halves(
    events: Receiver<IngestEvent>,
    post: &Post,
    read: Option<&JoinReader>,
) {
    let mut partners = HashMap::new();
    for event in events {
        let halves = match &event {
            IngestEvent::HalfJoined {
                card,
                id,
                partner,
                partner_is_the_cameras_jpeg,
            } => {
                let joined = (partner.clone(), *partner_is_the_cameras_jpeg);
                partners.insert((*card, *id), joined);
                None
            }
            IngestEvent::FileCopied { card, record, .. } => partners
                .remove(&(*card, record.id))
                .zip(read)
                .and_then(|((partner, is_the_cameras_jpeg), read)| {
                    HalvesRead::of(&partner, is_the_cameras_jpeg, record, read)
                })
                .map(Box::new),
            _ => None,
        };
        let camera_crop = match &event {
            IngestEvent::FileCopied { record, .. } => read_camera_crop(&record.path),
            _ => None,
        };
        post.send(IngestMessage::Copy {
            event: Box::new(event),
            read: ReadOnArrival {
                halves,
                camera_crop,
            },
        });
    }
}

fn report_not_started(post: &Post, cards: Vec<CardId>, error: &StartError) {
    post.send(IngestMessage::NotStarted {
        cards,
        problem: Problem::new("Ingest failed", describe(error)),
    });
}

fn rejection_problem(reason: &IngestError) -> Problem {
    let summary = match reason {
        IngestError::NotAFolder(_)
        | IngestError::ListCard { .. }
        | IngestError::ReadSource { .. } => "Card unreadable",
        _ => "Card not ingested",
    };
    Problem::new(summary, describe(reason))
}

fn codes_of(order: &IngestOrder) -> Arc<CodeReplacementSet> {
    let (codes, unreadable) = load_codes(&order.code_replacement_files);
    for error in unreadable {
        eprintln!("code replacements: {}", describe(&error));
    }
    Arc::new(codes)
}

fn writer_applying(
    template: Option<MetadataTemplate>,
    codes: Arc<CodeReplacementSet>,
) -> MetadataWriter {
    Box::new(move |file: FileForMetadata| {
        let written = match &template {
            Some(template) => apply_template_to_file(file, template, &codes),
            None => write_in_camera_rating_to_file(file),
        };
        Ok(written.unwrap_or_else(|error| MetadataOutput::Skipped(describe(&error))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::IngestOptions;
    use crate::ingest::inbox::Inbox;

    #[test]
    fn what_is_sent_to_a_thread_that_is_gone_is_reported_as_not_started() {
        let inbox = Inbox::default();
        let (commands, _) = mpsc::channel();
        let engine = Engine {
            commands,
            post: inbox.post(),
        };
        let folder = tempfile::tempdir().unwrap();
        let card = Card::open(folder.path()).unwrap();
        let id = card.id();
        let options = IngestOptions {
            destination: Some(folder.path().join("shoot")),
            ..IngestOptions::default()
        };

        let order = IngestOrder::from_choices(&options, None, &[]).unwrap();

        engine.ingest(order.clone(), vec![card.clone()]);
        engine.ingest_batch(order, card, FileBatch::default());

        let messages = inbox.take();
        assert!(matches!(
            messages.as_slice(),
            [
                IngestMessage::NotStarted { cards, .. },
                IngestMessage::NotStarted { cards: batch, .. },
            ] if *cards == [id] && *batch == [id]
        ));
    }
}
