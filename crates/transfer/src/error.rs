pub type Result<T> = std::result::Result<T, TransferError>;

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("login refused for {username} on {host}")]
    LoginRefused { username: String, host: String },
    #[error("host unreachable: {host}")]
    HostUnreachable { host: String },
    #[error("the connection to {host} dropped")]
    ConnectionDropped { host: String },
    #[error("the remote disk is full")]
    RemoteDiskFull,
    #[error("the server rejected the request: {message}")]
    ServerRejected { message: String },
    #[error(
        "no password in the OS keychain for {account}: add one with `cull upload presets add {account}`"
    )]
    KeychainPasswordMissing { account: String },
    #[error("the OS keychain is unavailable: {message}")]
    KeychainUnavailable { message: String },
    #[error("cannot get the destination's password: {message}")]
    CredentialUnresolved { message: String },
    #[error("cannot read the private key {path}: {message}")]
    KeyFileUnreadable { path: String, message: String },
    #[error("invalid destination URL {url}: {message}")]
    InvalidDestinationUrl { url: String, message: String },
    #[error("no such upload preset: {name}")]
    PresetNotFound { name: String },
    #[error("cannot read the presets file {path}: {message}")]
    PresetFileUnreadable { path: String, message: String },
    #[error("invalid presets file {path}: {message}")]
    PresetFileInvalid { path: String, message: String },
    #[error("the preset {name} is missing a {field}")]
    PresetIncomplete { name: String, field: &'static str },
    #[error("the preset {name} uses a key file, which only SFTP supports")]
    PresetAuthUnsupported { name: String },
    #[error("a key file cannot authenticate {protocol}")]
    KeyFileUnsupported { protocol: &'static str },
    #[error("cannot create the remote directory {path}: {message}")]
    RemoteDirectoryUncreatable { path: String, message: String },
    #[error("cannot rename the remote file {from} to {to}: {message}")]
    RemoteRenameFailed {
        from: String,
        to: String,
        message: String,
    },
    #[error("cannot open the local file {path}: {message}")]
    LocalFileUnreadable { path: String, message: String },
    #[error("the file name of {path} is not valid UTF-8")]
    LocalFileNameNotUtf8 { path: String },
    #[error("the upload was canceled")]
    Canceled,
}

impl TransferError {
    pub(crate) fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::HostUnreachable { .. } | Self::ConnectionDropped { .. }
        )
    }
}
