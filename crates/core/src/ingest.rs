use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{ImageId, ImageRecord};

/// One inserted card (one mounted volume) for the lifetime of an ingest session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CardId(pub u32);

/// Everything the ingest engine tells the rest of the app. Sent over a channel from ingest
/// worker threads; the UI applies them in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum IngestEvent {
    /// A volume with a DCIM folder appeared (or a folder was added as a fake card).
    CardDetected {
        card: CardId,
        label: String,
        mount: PathBuf,
    },
    /// The card was listed. `files` is in the order they will be copied (filename order),
    /// so the UI can show placeholders immediately. Ids are assigned here.
    CardListed {
        card: CardId,
        files: Vec<(ImageId, PathBuf)>,
        total_bytes: u64,
    },
    /// A file finished copying to every destination and was verified.
    /// `preview_jpeg` is the embedded preview pulled from the bytes already in memory,
    /// when the ingest pipeline extracted it; the UI decodes it without touching disk.
    FileCopied {
        card: CardId,
        record: ImageRecord,
        preview_jpeg: Option<Vec<u8>>,
    },
    /// A file was skipped because the ingest ledger says it was already copied.
    FileSkipped {
        card: CardId,
        id: ImageId,
        reason: String,
    },
    FileFailed {
        card: CardId,
        id: ImageId,
        error: String,
    },
    Progress {
        card: CardId,
        files_done: u32,
        files_total: u32,
        bytes_done: u64,
        bytes_total: u64,
    },
    CardFinished {
        card: CardId,
    },
    CardRemoved {
        card: CardId,
    },
}
