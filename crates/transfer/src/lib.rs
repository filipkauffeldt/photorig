pub mod keychain;
pub mod known_hosts;

mod destination;
mod error;
mod ftp;
mod job;
mod preset;
mod queue;
mod sftp;
mod transport;

pub use destination::{Credential, ResolvedDestination};
pub use error::{Result, TransferError};
pub use ftp::ftps_certificate_fingerprint;
pub use job::{JobId, UploadEvent, UploadJob};
pub use preset::{AuthMethod, DestinationPreset, PresetFile, Protocol, is_sha256_fingerprint};
pub use queue::{QueueOptions, UploadQueue};
pub use transport::test_connection;
