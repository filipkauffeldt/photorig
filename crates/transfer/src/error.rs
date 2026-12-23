use crate::TrustProblem;

pub type Result<T> = std::result::Result<T, TransferError>;

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("login refused for {username} on {host}")]
    LoginRefused { username: String, host: String },
    #[error("host unreachable: {host}")]
    HostUnreachable { host: String },
    #[error("{destination} now points at another server")]
    ServerChanged { destination: String },
    #[error("the connection to {host} dropped")]
    ConnectionDropped { host: String },
    #[error("timed out waiting for {awaited} from {host}")]
    ServerSilent { host: String, awaited: &'static str },
    #[error("the remote disk is full")]
    RemoteDiskFull,
    #[error("port {port} speaks SSH: choose SFTP")]
    PortSpeaksSsh { port: u16 },
    #[error("the server rejected the request: {message}")]
    ServerRejected { message: String },
    #[error("{message}")]
    ServerNotAvailable { message: String },
    #[error("no password saved for this destination")]
    KeychainPasswordMissing { account: String },
    #[error("the saved password is for another server")]
    PasswordForAnotherHost,
    #[error("the OS keychain is unavailable: {message}")]
    KeychainUnavailable { message: String },
    #[error("cannot get the destination's password: {message}")]
    CredentialUnresolved { message: String },
    #[error("cannot read the private key {path}: {message}")]
    KeyFileUnreadable { path: String, message: String },
    #[error("invalid destination URL: {message}")]
    InvalidDestinationUrl { message: &'static str },
    #[error("no such upload preset: {name}")]
    PresetNotFound { name: String },
    #[error("cannot read the presets file {path}: {message}")]
    PresetFileUnreadable { path: String, message: String },
    #[error("invalid presets file {path}: {message}")]
    PresetFileInvalid { path: String, message: String },
    #[error("the preset {name} is missing a {field}")]
    PresetIncomplete { name: String, field: &'static str },
    #[error("the preset {name} signs in with SSH, which only SFTP supports")]
    PresetAuthUnsupported { name: String },
    #[error("{protocol} takes only a password")]
    SshSignInUnsupported { protocol: &'static str },
    #[error("the private key {path} needs its passphrase")]
    KeyPassphraseMissing { path: String },
    #[error("wrong passphrase for the private key {path}")]
    KeyPassphraseWrong { path: String },
    #[error("no SSH agent is running")]
    AgentNotRunning,
    #[error("the SSH agent has no keys")]
    AgentHasNoKeys,
    #[error("the SSH agent did not answer")]
    AgentSilent,
    #[error("the SSH agent did not sign")]
    AgentDidNotSign,
    #[error("{host} accepted none of the SSH agent's keys for {username}")]
    AgentKeysRefused { username: String, host: String },
    #[error("{host} closed the connection after {tried} keys from the SSH agent")]
    AgentKeysCutOff { host: String, tried: usize },
    #[error("cannot create the remote directory {path}: {message}")]
    RemoteDirectoryUncreatable { path: String, message: String },
    #[error("cannot rename the remote file {from} to {to}: {message}")]
    RemoteRenameFailed {
        from: String,
        to: String,
        message: String,
    },
    #[error(
        "host key for {host} changed: remembered {remembered_fingerprint}, server presented {presented_fingerprint}"
    )]
    HostKeyChanged {
        host: String,
        remembered_fingerprint: String,
        presented_fingerprint: String,
        presented_key: String,
    },
    #[error("a different host key is already saved for {host} ({remembered_fingerprint})")]
    OtherHostKeyRemembered {
        host: String,
        remembered_fingerprint: String,
        presented_fingerprint: String,
    },
    #[error("the host key of {host} is not trusted")]
    HostKeyNotTrusted {
        host: String,
        presented_fingerprint: String,
        presented_key: String,
    },
    #[error("cannot read the known-hosts file {path}: {message}")]
    KnownHostsUnreadable { path: String, message: String },
    #[error("invalid known-hosts file {path}: {message}")]
    KnownHostsInvalid { path: String, message: String },
    #[error("cannot write the known-hosts file {path}: {message}")]
    KnownHostsUnwritable { path: String, message: String },
    #[error("cannot find the user config directory for the SFTP known-hosts store")]
    KnownHostsStoreUnavailable,
    #[error(
        "the server certificate for {host} does not match the pinned fingerprint SHA-256 {expected_fingerprint}"
    )]
    PinnedCertificateMismatch {
        host: String,
        expected_fingerprint: String,
    },
    #[error("the certificate of {host} is not trusted")]
    CertificateNotTrusted { host: String },
    #[error("the preset {name} pins an invalid SHA-256 fingerprint: {fingerprint}")]
    PinnedCertificateInvalid { name: String, fingerprint: String },
    #[error(
        "a certificate fingerprint can only be fetched for an FTPS destination, not {protocol}"
    )]
    FingerprintFetchUnsupported { protocol: &'static str },
    #[error("the server {host} presented no certificate")]
    ServerCertificateMissing { host: String },
    #[error("cannot open the local file {path}: {message}")]
    LocalFileUnreadable { path: String, message: String },
    #[error("the file name of {path} is not valid UTF-8")]
    LocalFileNameNotUtf8 { path: String },
    #[error("the remote name {name:?} contains a control character")]
    RemoteNameHasControlCharacter { name: String },
    #[error("{cause}; look for the old file at {old_path}")]
    OldFileLeftBehind {
        old_path: String,
        cause: Box<TransferError>,
    },
    #[error("the new file is in place, but the old one is still at {old_path}: {cause}")]
    OldFileNotRemoved {
        old_path: String,
        cause: Box<TransferError>,
    },
    #[error("no free name for {file_name} on the server")]
    NoFreeRemoteName { file_name: String },
    #[error("the upload was canceled")]
    Canceled,
    #[error("the work stopped unexpectedly")]
    StoppedUnexpectedly,
    #[error("the file to send was deleted")]
    SourceDeleted,
}

impl TransferError {
    pub fn trust_problem(&self) -> Option<TrustProblem> {
        match self {
            Self::CertificateNotTrusted { .. } => Some(TrustProblem::CertificateNotTrusted),
            Self::PinnedCertificateMismatch { .. } => Some(TrustProblem::CertificateChanged),
            Self::HostKeyNotTrusted { .. } => Some(TrustProblem::HostKeyNotTrusted),
            Self::HostKeyChanged { .. } => Some(TrustProblem::HostKeyChanged),
            Self::OldFileLeftBehind { cause, .. } | Self::OldFileNotRemoved { cause, .. } => {
                cause.trust_problem()
            }
            _ => None,
        }
    }

    pub(crate) fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::HostUnreachable { .. }
                | Self::ConnectionDropped { .. }
                | Self::ServerSilent { .. }
                | Self::ServerNotAvailable { .. }
        )
    }
}
