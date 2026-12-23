//! What PhotoRig remembers between starts, in one SQLite database. TOML files keep only settings.

mod database;
mod destinations;
mod host_keys;
mod path_column;
mod rows;
mod uploads;

pub use database::{
    OpenedStateDatabase, StateDatabase, StateError, default_path, open_or_start_over,
};
pub use destinations::{DestinationRow, PasswordNotMoved};
pub use host_keys::trusted_host_keys;
pub use rows::{FolderHistoryRows, FolderViewRow, TemplateRows, Writing};
pub use uploads::{QueuedUploadKey, QueuedUploadRow, SendRow};
