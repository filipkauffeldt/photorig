use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use photorig_core::CardId;
use photorig_ingest::{
    Card, FileBatch, FileForMetadata, IngestError, IngestSession, MetadataOutput, MetadataWriter,
    RejectedCard,
};
use photorig_meta::{CodeReplacementSet, MetadataTemplate};

use super::inbox::{IngestMessage, Post};
use super::metadata_writer::{apply_template_to_file, write_in_camera_rating_to_file};
use super::name_codes::hot_code_in_a_name;
use super::order::{IngestOrder, OrderError, load_codes};
use crate::error::{AppError, describe};
use crate::problem::Problem;

const EVENT_QUEUE_LENGTH: usize = 64;

pub(crate) type WriterWrapper = Box<dyn Fn(MetadataWriter) -> MetadataWriter + Send>;

enum Command {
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
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Order(#[from] OrderError),
    #[error(transparent)]
    Ingest(#[from] IngestError),
    #[error("cannot start a worker thread")]
    SpawnThread(#[from] std::io::Error),
}

struct Driver {
    post: Post,
    ledger: PathBuf,
    wrap_writer: WriterWrapper,
    sessions: Vec<(IngestOrder, IngestSession)>,
}

impl Engine {
    pub(crate) fn start(
        post: Post,
        ledger: PathBuf,
        wrap_writer: WriterWrapper,
    ) -> Result<Self, AppError> {
        let (commands, received) = mpsc::channel();
        let driver = Driver {
            post,
            ledger,
            wrap_writer,
            sessions: Vec::new(),
        };
        std::thread::Builder::new()
            .name("ingest".into())
            .spawn(move || driver.run(received))
            .map_err(|source| AppError::SpawnWorkerThread { source })?;
        Ok(Self { commands })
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
        self.commands
            .send(command)
            .expect("the ingest thread lives as long as its engine");
    }
}

impl Driver {
    fn run(mut self, commands: Receiver<Command>) {
        for command in commands {
            match command {
                Command::Start { order, cards } => self.add_cards(order, cards),
                Command::StartBatch { order, card, batch } => self.add_batch(order, card, batch),
                Command::CancelCard(card) => self.cancel_card(card),
                Command::Retire => self.finish_every_session(),
            }
        }
    }

    fn add_cards(&mut self, order: IngestOrder, cards: Vec<Card>) {
        let ids: Vec<CardId> = cards.iter().map(Card::id).collect();
        let rejected = match self.session_for(order) {
            Ok(session) => session.add_cards(cards),
            Err(error) => return self.report_not_started(ids, &error),
        };
        self.report_rejected(rejected);
    }

    fn add_batch(&mut self, order: IngestOrder, card: Card, batch: FileBatch) {
        let id = card.id();
        let rejected = match self.session_for(order) {
            Ok(session) => session.add_batch(card, batch),
            Err(error) => return self.report_not_started(vec![id], &error),
        };
        self.report_rejected(rejected);
    }

    fn report_not_started(&self, cards: Vec<CardId>, error: &StartError) {
        self.post.send(IngestMessage::NotStarted {
            cards,
            problem: Problem::new("Ingest failed", describe(error)),
        });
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
        std::thread::Builder::new()
            .name("ingest-events".into())
            .spawn(move || {
                for event in received {
                    post.send(IngestMessage::Copy(Box::new(event)));
                }
            })?;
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
