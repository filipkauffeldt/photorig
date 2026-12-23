//! What PhotoRig remembers between starts, in one SQLite database. TOML files keep only settings.

mod database;
mod path_column;
mod rows;
mod uploads;

pub use database::{
    OpenedStateDatabase, StateDatabase, StateError, default_path, open_or_start_over,
};
pub use rows::{FolderHistoryRows, FolderViewRow, TemplateRows, Writing};
pub use uploads::{QueuedUploadKey, QueuedUploadRow, SendRow};
