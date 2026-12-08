use std::path::PathBuf;

use photorig_core::{CardId, IngestEvent};
use photorig_ingest::{Card, CardSurvey};

use super::eject::EjectError;
use super::media::Media;
use crate::problem::Problem;

#[derive(Debug)]
pub(crate) enum IngestMessage {
    Copy(Box<IngestEvent>),
    CardRejected {
        card: CardId,
        problem: Problem,
    },
    NotStarted {
        cards: Vec<CardId>,
        problem: Problem,
    },
    TemplateSkipped {
        photo: String,
        reason: String,
    },
    VolumeAppeared {
        card: Card,
        media: Media,
    },
    VolumeDisappeared(CardId),
    CardSurveyed {
        card: CardId,
        destination: Option<PathBuf>,
        survey: CardSurvey,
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
