use std::sync::mpsc;
use std::time::Duration;

use photorig_core::IngestEvent;
use photorig_ingest::{Card, CardWatcher, watch_cards};

use super::inbox::{IngestMessage, Post};
use super::media::media_mounted_at;
use crate::error::{AppError, describe};

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const EVENT_QUEUE_LENGTH: usize = 32;

pub(crate) fn watch_volumes(post: Post) -> Result<CardWatcher, AppError> {
    let (events, received) = mpsc::sync_channel(EVENT_QUEUE_LENGTH);
    std::thread::Builder::new()
        .name("card-watch".into())
        .spawn(move || {
            for event in received {
                if let Some(message) = message_about(event) {
                    post.send(message);
                }
            }
        })
        .map_err(|source| AppError::SpawnWorkerThread { source })?;
    Ok(watch_cards(POLL_INTERVAL, events))
}

fn message_about(event: IngestEvent) -> Option<IngestMessage> {
    match event {
        IngestEvent::CardDetected { mount, .. } => match Card::open(&mount) {
            Ok(card) => Some(IngestMessage::VolumeAppeared {
                card,
                media: media_mounted_at(&mount),
            }),
            Err(error) => {
                eprintln!("card at {}: {}", mount.display(), describe(&error));
                None
            }
        },
        IngestEvent::CardRemoved { card } => Some(IngestMessage::VolumeDisappeared(card)),
        _ => None,
    }
}
