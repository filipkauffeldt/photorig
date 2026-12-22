use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

use crate::media::is_heif_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ImageId(pub u64);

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

    pub fn swaps_dimensions(self) -> bool {
        matches!(
            self,
            Self::Transpose | Self::Rotate90 | Self::Transverse | Self::Rotate270
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraInfo {
    pub model: Option<String>,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceInfo {
    pub card: crate::CardId,
    pub original_path: PathBuf,
}

/// A photo is rejected or has 0 to 5 stars. A rejected photo orders below an unrated one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(try_from = "i8", into = "i8")]
pub struct Rating(i8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not a rating")]
pub struct NotARating(pub i8);

impl Rating {
    // Lightroom, Bridge and Capture One write a rejected photo as `xmp:Rating="-1"`.
    pub const REJECTED: Self = Self(-1);

    pub fn new(stars: u8) -> Option<Self> {
        i8::try_from(stars)
            .ok()
            .and_then(|stars| Self::try_from(stars).ok())
    }

    /// A rejected photo has no stars.
    pub fn stars(self) -> u8 {
        u8::try_from(self.0).unwrap_or(0)
    }

    pub fn is_rejected(self) -> bool {
        self == Self::REJECTED
    }
}

impl TryFrom<i8> for Rating {
    type Error = NotARating;

    fn try_from(value: i8) -> Result<Self, Self::Error> {
        match value {
            -1..=5 => Ok(Self(value)),
            _ => Err(NotARating(value)),
        }
    }
}

impl From<Rating> for i8 {
    fn from(rating: Rating) -> i8 {
        rating.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorLabel {
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageRecord {
    pub id: ImageId,
    pub path: PathBuf,
    pub companion: Option<PathBuf>,
    #[serde(default)]
    pub voice_memo: Option<PathBuf>,
    pub source: Option<SourceInfo>,
    pub capture_time: Option<NaiveDateTime>,
    pub camera: CameraInfo,
    pub orientation: Orientation,
    pub file_size: u64,
    pub tagged: bool,
    pub rating: Rating,
    pub label: Option<ColorLabel>,
    #[serde(default)]
    pub shooting: crate::ShootingData,
}

impl ImageRecord {
    /// The companion that keeps metadata of its own, as a JPEG does. A HEIF beside a raw keeps
    /// none: the two are one picture with one sidecar.
    pub fn companion_with_own_metadata(&self) -> Option<&Path> {
        self.companion
            .as_deref()
            .filter(|companion| !is_heif_path(companion))
    }
}
