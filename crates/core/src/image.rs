use std::path::PathBuf;

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

/// Stable id for an image within one running session. Assigned by whoever first
/// discovers the file (ingest or folder scan); never reused within a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ImageId(pub u64);

/// EXIF orientation, values 1..=8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Orientation {
    #[default]
    Normal = 1,
    FlipH = 2,
    Rotate180 = 3,
    FlipV = 4,
    Transpose = 5,
    Rotate90 = 6,
    Transverse = 7,
    Rotate270 = 8,
}

impl Orientation {
    pub fn from_exif(v: u16) -> Self {
        match v {
            2 => Self::FlipH,
            3 => Self::Rotate180,
            4 => Self::FlipV,
            5 => Self::Transpose,
            6 => Self::Rotate90,
            7 => Self::Transverse,
            8 => Self::Rotate270,
            _ => Self::Normal,
        }
    }

    /// True when width and height swap on display.
    pub fn swaps_dimensions(self) -> bool {
        matches!(
            self,
            Self::Transpose | Self::Rotate90 | Self::Transverse | Self::Rotate270
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraInfo {
    /// e.g. "NIKON Z 6", "NIKON D5", "NIKON D750"
    pub model: Option<String>,
    pub serial: Option<String>,
}

/// Where a file came from. `None` on `ImageRecord::source` for images opened from a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceInfo {
    pub card: crate::CardId,
    /// Path on the card, e.g. `/media/filip/NIKON Z 6/DCIM/100NCZ_6/_DSC8330.NEF`.
    pub original_path: PathBuf,
}

/// 0 = unrated, 1..=5 stars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct Rating(pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorLabel {
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

/// One logical image in the browser. A RAW+JPEG pair is one record: `path` is the RAW,
/// `companion` the JPEG.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageRecord {
    pub id: ImageId,
    pub path: PathBuf,
    pub companion: Option<PathBuf>,
    pub source: Option<SourceInfo>,
    /// Capture time in camera-local time, with sub-second precision when the file has it.
    pub capture_time: Option<NaiveDateTime>,
    pub camera: CameraInfo,
    pub orientation: Orientation,
    pub file_size: u64,
    /// Photo Mechanic-style "tag" (a boolean pick).
    pub tagged: bool,
    pub rating: Rating,
    pub label: Option<ColorLabel>,
}
