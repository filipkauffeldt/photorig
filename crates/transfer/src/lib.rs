pub mod keychain;
pub mod known_hosts;

mod agent;
mod commit;
mod destination;
mod error;
mod fingerprint;
mod ftp;
mod identity;
mod job;
mod key_file;
mod placement;
mod preset;
mod queue;
mod secret;
mod server_wait;
mod sftp;
mod sign_in;
mod source_hold;
mod transport;
mod withdrawal;

pub use destination::{Credential, KeyPassphrase, ResolvedDestination};
pub use error::{Result, TransferError};
pub use ftp::{ftps_certificate_fingerprint, ftps_server_identity};
pub use identity::{ServerIdentity, TrustProblem, fingerprint_in_groups};
pub use job::{IfExists, JobId, UploadEvent, UploadJob};
pub use known_hosts::TrustedHostKeys;
pub use placement::numbered_file_name;
pub use preset::{
    AuthMethod, DestinationPreset, PresetFile, Protocol, fresh_preset_id, is_sha256_fingerprint,
};
pub use queue::{QueueOptions, UploadQueue};
pub use secret::Secret;
pub use source_hold::SourceNow;
pub use transport::{test_connection, test_connection_with_known_hosts};
