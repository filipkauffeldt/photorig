use std::fs::File;
use std::io::Read as _;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use russh::keys::PrivateKeyWithHashAlg;
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _};

use crate::keychain;
use crate::transport::Transport;
use crate::{Credential, ResolvedDestination, Result, TransferError};

const CHUNK_SIZE: usize = 64 * 1024;

static SFTP_RUNTIME: LazyLock<tokio::runtime::Runtime> =
    LazyLock::new(|| tokio::runtime::Runtime::new().expect("the SFTP runtime starts"));

struct TrustingClientHandler;

impl russh::client::Handler for TrustingClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &russh::keys::PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        Ok(true)
    }
}

pub(crate) struct SftpTransport {
    host: String,
    session: russh::client::Handle<TrustingClientHandler>,
    sftp: SftpSession,
}

impl SftpTransport {
    pub(crate) fn connect(
        destination: &ResolvedDestination,
        connect_timeout: Duration,
    ) -> Result<Self> {
        let host = destination.host.clone();
        let username = destination.username.clone();
        let credential = destination.credential.clone();
        let port = destination.port;
        SFTP_RUNTIME.block_on(async move {
            let mut session = tokio::time::timeout(
                connect_timeout,
                russh::client::connect(
                    Arc::new(russh::client::Config::default()),
                    (host.as_str(), port),
                    TrustingClientHandler,
                ),
            )
            .await
            .map_err(|_| TransferError::HostUnreachable { host: host.clone() })?
            .map_err(|_| TransferError::HostUnreachable { host: host.clone() })?;
            match authenticate(&mut session, &username, &credential, &host).await {
                Ok(()) => {}
                Err(failure) => return Err(failure),
            }
            let channel = session
                .channel_open_session()
                .await
                .map_err(|_| TransferError::ConnectionDropped { host: host.clone() })?;
            channel
                .request_subsystem(true, "sftp")
                .await
                .map_err(|_| TransferError::ConnectionDropped { host: host.clone() })?;
            let sftp = SftpSession::new(channel.into_stream())
                .await
                .map_err(|failure| map_sftp_error(failure, &host))?;
            Ok(Self {
                host,
                session,
                sftp,
            })
        })
    }
}

async fn authenticate(
    session: &mut russh::client::Handle<TrustingClientHandler>,
    username: &str,
    credential: &Credential,
    host: &str,
) -> Result<()> {
    let authentication = match credential {
        Credential::Password(password) => {
            session
                .authenticate_password(username.to_owned(), password.clone())
                .await
        }
        Credential::Keychain { account } => {
            let password = keychain::password(account)?;
            session
                .authenticate_password(username.to_owned(), password)
                .await
        }
        Credential::KeyFile { path } => {
            let private_key = russh::keys::load_secret_key(path, None).map_err(|failure| {
                TransferError::KeyFileUnreadable {
                    path: path.display().to_string(),
                    message: failure.to_string(),
                }
            })?;
            let key = PrivateKeyWithHashAlg::new(Arc::new(private_key), None);
            session
                .authenticate_publickey(username.to_owned(), key)
                .await
        }
    };
    match authentication {
        Ok(authenticated) if authenticated.success() => Ok(()),
        Ok(_) => Err(TransferError::LoginRefused {
            username: username.into(),
            host: host.into(),
        }),
        Err(_) => Err(TransferError::ConnectionDropped { host: host.into() }),
    }
}

impl Transport for SftpTransport {
    fn ensure_remote_directory(&mut self, remote_directory: &str) -> Result<()> {
        if remote_directory.is_empty() {
            return Ok(());
        }
        let host = self.host.clone();
        let sftp = &self.sftp;
        let absolute = remote_directory.starts_with('/');
        let segments: Vec<&str> = remote_directory
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        SFTP_RUNTIME.block_on(async {
            let mut walked = String::new();
            for segment in segments {
                if walked.is_empty() {
                    walked = if absolute {
                        format!("/{segment}")
                    } else {
                        segment.into()
                    };
                } else {
                    walked = format!("{walked}/{segment}");
                }
                if let Err(failure) = sftp.create_dir(&walked).await {
                    let exists = sftp
                        .try_exists(&walked)
                        .await
                        .map_err(|lookup_failure| map_sftp_error(lookup_failure, &host))?;
                    if !exists {
                        return Err(TransferError::RemoteDirectoryUncreatable {
                            path: walked,
                            message: map_sftp_error(failure, &host).to_string(),
                        });
                    }
                }
            }
            Ok(())
        })
    }

    fn remote_file_size(&mut self, remote_path: &str) -> Result<Option<u64>> {
        let host = self.host.clone();
        let sftp = &self.sftp;
        SFTP_RUNTIME.block_on(async {
            match sftp.metadata(remote_path).await {
                Ok(metadata) => Ok(Some(metadata.size.unwrap_or(0))),
                Err(failure) if is_no_such_file(&failure) => Ok(None),
                Err(failure) => Err(map_sftp_error(failure, &host)),
            }
        })
    }

    fn upload_file(
        &mut self,
        source: &mut File,
        remote_path: &str,
        offset: u64,
        on_chunk: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        let host = self.host.clone();
        let sftp = &self.sftp;
        let flags = if offset == 0 {
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE
        } else {
            OpenFlags::CREATE | OpenFlags::WRITE
        };
        SFTP_RUNTIME.block_on(async {
            let mut remote_file = sftp
                .open_with_flags(remote_path, flags)
                .await
                .map_err(|failure| map_sftp_error(failure, &host))?;
            if offset > 0 {
                remote_file
                    .seek(std::io::SeekFrom::Start(offset))
                    .await
                    .map_err(|_| TransferError::ConnectionDropped { host: host.clone() })?;
            }
            let mut buffer = vec![0u8; CHUNK_SIZE];
            let mut bytes_sent = offset;
            loop {
                let read_bytes = source.read(&mut buffer)?;
                if read_bytes == 0 {
                    break;
                }
                remote_file
                    .write_all(&buffer[..read_bytes])
                    .await
                    .map_err(|_| TransferError::ConnectionDropped { host: host.clone() })?;
                bytes_sent += read_bytes as u64;
                on_chunk(bytes_sent)?;
            }
            remote_file
                .shutdown()
                .await
                .map_err(|_| TransferError::ConnectionDropped { host: host.clone() })?;
            Ok(())
        })
    }

    fn rename_file(&mut self, from: &str, to: &str) -> Result<()> {
        let host = self.host.clone();
        let sftp = &self.sftp;
        SFTP_RUNTIME.block_on(async {
            sftp.rename(from, to)
                .await
                .map_err(|failure| TransferError::RemoteRenameFailed {
                    from: from.into(),
                    to: to.into(),
                    message: map_sftp_error(failure, &host).to_string(),
                })
        })
    }
}

impl Drop for SftpTransport {
    fn drop(&mut self) {
        let session_disconnect =
            self.session
                .disconnect(russh::Disconnect::ByApplication, "upload finished", "en-US");
        let _ = SFTP_RUNTIME.block_on(session_disconnect);
    }
}

fn is_no_such_file(failure: &SftpError) -> bool {
    matches!(
        failure,
        SftpError::Status(status) if status.status_code == StatusCode::NoSuchFile
    )
}

fn map_sftp_error(failure: SftpError, host: &str) -> TransferError {
    match &failure {
        SftpError::Status(status) if status.status_code == StatusCode::ConnectionLost => {
            TransferError::ConnectionDropped { host: host.into() }
        }
        SftpError::Timeout => TransferError::ConnectionDropped { host: host.into() },
        other => TransferError::ServerRejected {
            message: other.to_string(),
        },
    }
}
