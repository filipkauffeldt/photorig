mod compose;
mod mark;

use std::path::PathBuf;

use photorig_preview::RgbaImage;
use serde::{Deserialize, Serialize};

pub(crate) const DEFAULT_SIZE_PERCENT: u8 = 20;
pub(crate) const DEFAULT_OPACITY_PERCENT: u8 = 60;
pub(crate) const SMALLEST_PERCENT: u8 = 1;
pub(crate) const LARGEST_PERCENT: u8 = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum GridPosition {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    #[default]
    BottomRight,
}

impl GridPosition {
    pub(crate) const ALL: [GridPosition; 9] = [
        GridPosition::TopLeft,
        GridPosition::Top,
        GridPosition::TopRight,
        GridPosition::Left,
        GridPosition::Center,
        GridPosition::Right,
        GridPosition::BottomLeft,
        GridPosition::Bottom,
        GridPosition::BottomRight,
    ];

    pub(crate) fn column(self) -> u32 {
        Self::ALL.iter().position(|&cell| cell == self).unwrap_or(0) as u32 % 3
    }

    pub(crate) fn row(self) -> u32 {
        Self::ALL.iter().position(|&cell| cell == self).unwrap_or(0) as u32 / 3
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum WatermarkMark {
    Logo {
        #[serde(with = "crate::saved_path")]
        file: PathBuf,
    },
    Text {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Watermark {
    pub(crate) mark: WatermarkMark,
    pub(crate) position: GridPosition,
    pub(crate) size_percent: u8,
    pub(crate) opacity_percent: u8,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WatermarkError {
    #[error(
        "cannot read the logo {}: {message}",
        photorig_core::path::display_path(path)
    )]
    LogoUnreadable { path: PathBuf, message: String },
    #[error(
        "cannot decode the logo {}: {message}",
        photorig_core::path::display_path(path)
    )]
    LogoUndecodable { path: PathBuf, message: String },
    #[error("the watermark has nothing to draw")]
    NothingToDraw,
    #[error("cannot scale the watermark: {0}")]
    CannotScale(String),
}

pub(crate) fn apply_watermark(
    photo: RgbaImage,
    watermark: &Watermark,
) -> Result<RgbaImage, WatermarkError> {
    let mark = mark::rasterize(&watermark.mark)?;
    let scaled = compose::scale_for_photo(mark, &photo, watermark.size_percent)?;
    let top_left = compose::top_left_on_grid(watermark.position, &photo, &scaled);
    Ok(compose::blend_onto(
        photo,
        &scaled,
        top_left,
        watermark.opacity_percent,
    ))
}

#[cfg(test)]
mod tests;
