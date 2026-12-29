//! What PhotoRig remembers between starts, in one SQLite database. TOML files keep only settings.

mod database;
mod destinations;
mod host_keys;
mod path_column;
mod rows;
mod uploads;
mod watched_folders;

pub use database::{
    OpenedStateDatabase, StateDatabase, StateError, default_path, destinations_saved_in,
    open_or_start_over, open_or_start_over_even_if_newer,
};
pub use destinations::{DestinationRow, PasswordNotMoved};
pub use host_keys::trusted_host_keys;
pub use rows::{FolderHistoryRows, FolderViewRow, TemplateRows, Writing};
pub use uploads::{QueuedUploadKey, QueuedUploadRow, SendRow};
