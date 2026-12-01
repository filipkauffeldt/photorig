//! Shared types for the culling experiment.
//!
//! Every other crate depends on these, so they change only through the coordinator
//! (see AGENTS.md). Keep this crate free of I/O and of UI dependencies.

pub mod image;
pub mod ingest;
pub mod keymap;
pub mod metadata;

pub use image::{CameraInfo, ColorLabel, ImageId, ImageRecord, Orientation, Rating, SourceInfo};
pub use ingest::{CardId, IngestEvent};
pub use keymap::{Action, Keymap, KeymapError};
pub use metadata::MetadataFields;
