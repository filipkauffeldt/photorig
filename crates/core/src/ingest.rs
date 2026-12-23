use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{ImageId, ImageRecord};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTiming {
    pub bytes: u64,
    pub read: Duration,
    pub write: Duration,
    pub durability: Duration,
    pub verify: Duration,
    pub metadata: Duration,
}

impl std::ops::Add for FileTiming {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            bytes: self.bytes + other.bytes,
            read: self.read + other.read,
            write: self.write + other.write,
            durability: self.durability + other.durability,
            verify: self.verify + other.verify,
            metadata: self.metadata + other.metadata,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CardId(pub u32);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileCounts {
    pub copied: u32,
    pub already_there: u32,
    pub missing: u32,
    pub failed: u32,
    pub without_metadata: u32,
    pub verified_from_cache: u32,
}

impl FileCounts {
    pub fn non_zero(&self) -> impl Iterator<Item = (u32, &'static str)> {
        [
            (self.copied, "copied"),
            (self.already_there, "already there"),
            (self.missing, "missing"),
            (self.failed, "failed"),
            (self.without_metadata, "without metadata"),
            (self.verified_from_cache, "verified from cache"),
        ]
        .into_iter()
        .filter(|(number, _)| *number > 0)
    }
}

impl std::ops::Add for FileCounts {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            copied: self.copied + other.copied,
            already_there: self.already_there + other.already_there,
            missing: self.missing + other.missing,
            failed: self.failed + other.failed,
            without_metadata: self.without_metadata + other.without_metadata,
            verified_from_cache: self.verified_from_cache + other.verified_from_cache,
        }
    }
}

#[allow(clippy::large_enum_variant)]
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
    /// The file about to be reported as copied is the other half of a picture that is already in
    /// the destination as `partner`, its raw or the camera's JPEG or HEIF.
    HalfJoined {
        card: CardId,
        id: ImageId,
        partner: PathBuf,
        /// `partner` is a JPEG that still is as its card held it, so all it says is the camera's.
        partner_is_the_cameras_jpeg: bool,
    },
    FileCopied {
        card: CardId,
        record: ImageRecord,
        preview_jpeg: Option<Vec<u8>>,
    },
    FileTimed {
        card: CardId,
        name: String,
        timing: FileTiming,
    },
    FileSkipped {
        card: CardId,
        id: ImageId,
        reason: String,
    },
    FileFailed {
        card: CardId,
        id: ImageId,
        #[serde(default)]
        name: String,
        error: String,
    },
    Progress {
        card: CardId,
        files_done: u32,
        files_total: u32,
        bytes_done: u64,
        bytes_total: u64,
        #[serde(default)]
        counts: FileCounts,
    },
    MetadataSkipped {
        card: CardId,
        name: String,
        reason: String,
    },
    CardFinished {
        card: CardId,
    },
    CardRemoved {
        card: CardId,
    },
    CardFailed {
        card: CardId,
    },
}
