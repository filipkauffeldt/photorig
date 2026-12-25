use std::path::PathBuf;

use photorig_core::{CardId, IngestEvent};
use photorig_ingest::{Card, CardSurvey, FolderEvent, IngestHistory, MediaLeftOnCard};
use photorig_meta::Crop;

use super::eject::EjectError;
use super::media::Media;
use crate::metadata::HalvesRead;
use crate::problem::Problem;

// Read off the UI thread, for the landing that follows.
#[derive(Debug, Default)]
pub(crate) struct ReadOnArrival {
    pub(crate) halves: Option<Box<HalvesRead>>,
    pub(crate) camera_crop: Option<Crop>,
}

#[derive(Debug)]
pub(crate) enum IngestMessage {
    Copy {
        event: Box<IngestEvent>,
        read: ReadOnArrival,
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
