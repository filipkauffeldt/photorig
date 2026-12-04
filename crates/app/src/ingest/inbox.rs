use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};

use cull_core::{CardId, IngestEvent};
use cull_ingest::{Card, CardSurvey};
use rune::Waker;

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

#[derive(Clone)]
pub(crate) struct Post {
    messages: Sender<IngestMessage>,
    waker: Arc<OnceLock<Waker>>,
}

impl Post {
    pub(crate) fn send(&self, message: IngestMessage) {
        if self.messages.send(message).is_err() {
            return;
        }
        if let Some(wake) = self.waker.get() {
            wake();
        }
    }
}

pub(crate) struct Inbox {
    post: Post,
    messages: Receiver<IngestMessage>,
}

impl Default for Inbox {
    fn default() -> Self {
        let (sender, messages) = mpsc::channel();
        Self {
            post: Post {
                messages: sender,
                waker: Arc::default(),
            },
            messages,
        }
    }
}

impl Inbox {
    pub(crate) fn post(&self) -> Post {
        self.post.clone()
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        self.post.waker.set(waker).ok();
    }

    pub(crate) fn take(&self) -> Vec<IngestMessage> {
        self.messages.try_iter().collect()
    }
}
