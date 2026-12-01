use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{ImageId, ImageRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CardId(pub u32);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum IngestEvent {
    CardDetected {
        card: CardId,
        label: String,
        mount: PathBuf,
    },
    CardListed {
        card: CardId,
        files: Vec<(ImageId, PathBuf)>,
        total_bytes: u64,
    },
    FileCopied {
        card: CardId,
        record: ImageRecord,
        preview_jpeg: Option<Vec<u8>>,
    },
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
