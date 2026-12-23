use std::path::PathBuf;

use photorig_core::{CardId, IngestEvent};
use photorig_ingest::{Card, CardSurvey, FolderEvent, IngestHistory, MediaLeftOnCard};

use super::eject::EjectError;
use super::media::Media;
use crate::metadata::HalvesRead;
use crate::problem::Problem;

#[derive(Debug)]
pub(crate) enum IngestMessage {
    Copy {
        event: Box<IngestEvent>,
        halves: Option<Box<HalvesRead>>,
    },
    CardRejected {
        card: CardId,
        problem: Problem,
    },
    NotStarted {
        cards: Vec<CardId>,
        problem: Problem,
    },
    VolumeAppeared {
        card: Card,
        media: Media,
    },
    VolumeDisappeared(CardId),
    Folder {
        serial: u64,
        event: FolderEvent,
    },
    CardSurveyed {
        card: CardId,
        history: Option<IngestHistory>,
        survey: CardSurvey,
    },
    LeftOnCardCounted {
        card: CardId,
        left: MediaLeftOnCard,
    },
    FreeSpaceMeasured {
        folder: PathBuf,
        available: Option<u64>,
    },
    CardEjected {
        card: CardId,
        label: String,
        result: Result<(), EjectError>,
    },
}

pub(crate) type Post = crate::inbox::Post<IngestMessage>;
pub(crate) type Inbox = crate::inbox::Inbox<IngestMessage>;
