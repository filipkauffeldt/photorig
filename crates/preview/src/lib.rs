//! Embedded-JPEG extraction from RAW (NEF first), scaled JPEG decode, thumbnail/preview cache.
//!
//! A NEF carries several ready-made JPEGs next to the sensor data. This crate finds them,
//! reads only the bytes it needs, and turns them into upright RGBA at the size asked for.
//! Everything is synchronous and `Send`, meant to be called from worker threads.
//!
//! From bytes already in memory (ingest):
//!
//! ```no_run
//! # fn main() -> cull_preview::Result<()> {
//! # let bytes: Vec<u8> = Vec::new();
//! let info = cull_preview::NefInfo::from_bytes(&bytes)?;
//! if let Some(preview) = info.preview_for(cull_preview::THUMBNAIL_EDGE) {
//!     let jpeg_or_rgb = preview.slice(&bytes)?; // no copy, still unrotated
//!     let upright = cull_preview::render_from_bytes(&info, &bytes, 320)?;
//! }
//! # Ok(()) }
//! ```
//!
//! A preview's bytes are as the camera stored them, so whoever decodes them passes the
//! result through [`orient`] with [`NefInfo::orientation`]. The `render` functions and the
//! [`PreviewCache`] already return upright pixels.
//!
//! From a file, reading only the header and the chosen JPEG:
//!
//! ```no_run
//! # fn main() -> cull_preview::Result<()> {
//! let mut nef = cull_preview::NefFile::open("DSC_0001.NEF")?;
//! let screen = nef.render(cull_preview::SCREEN_EDGE)?;
//! # Ok(()) }
//! ```

mod cache;
mod decode;
mod error;
mod nef;
mod orient;
mod tiff;

pub use cache::{CacheKey, CacheLevel, PreviewCache};
pub use decode::{Backend, RgbaImage, decode_jpeg, decode_jpeg_with, encode_jpeg, resize_to_fit};
pub use error::{Error, Result};
pub use nef::{NefFile, NefInfo, Preview, PreviewFormat, PreviewKind, render_from_bytes};
pub use orient::orient;

/// Longest edge of a cached grid thumbnail.
pub const THUMBNAIL_EDGE: u32 = 320;
/// Longest edge of a cached fit-to-screen preview.
pub const SCREEN_EDGE: u32 = 2048;
