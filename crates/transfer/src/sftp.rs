use std::fs::File;
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use std::time::Duration;

use russh::keys::PrivateKeyWithHashAlg;
use russh::keys::ssh_key::PublicKey;
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _};

use crate::keychain;
use crate::transport::Transport;
use crate::{Credential, ResolvedDestination, Result, TransferError, known_hosts};

const CHUNK_SIZE: usize = 64 * 1024;

static SFTP_RUNTIME: LazyLock<tokio::runtime::Runtime> =
    LazyLock::new(|| tokio::runtime::Runtime::new().expect("the SFTP runtime starts"));

enum HostKeyCheck {
    Pending,
    FirstUse {
        key: PublicKey,
    },
    Matched,
    Changed {
        remembered: PublicKey,
        presented: PublicKey,
    },
}

struct HostKeyCheckingHandler {
    remembered: Vec<PublicKey>,
    outcome: Arc<StdMutex<HostKeyCheck>>,
}

impl russh::client::Handler for HostKeyCheckingHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let presented = server_public_key.public_key();
        let first_remembered = self.remembered.first();
        let verdict = if self.remembered.contains(&presented) {
            HostKeyCheck::Matched
        } else if let Some(first_remembered) = first_remembered {
            HostKeyCheck::Changed {
                remembered: first_remembered.clone(),
                presented,
            }
        } else {
            HostKeyCheck::FirstUse {
                key: presented.clone(),
            }
        };
        let trusted = matches!(verdict, HostKeyCheck::Matched);
        *lock_verdict(&self.outcome) = verdict;
        Ok(trusted)
    }
}

fn lock_verdict(outcome: &Arc<StdMutex<HostKeyCheck>>) -> std::sync::MutexGuard<'_, HostKeyCheck> {
    match outcome.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) struct SftpTransport {
    host: String,
    session: russh::client::Handle<HostKeyCheckingHandler>,
    sftp: SftpSession,
}

impl SftpTransport {
    pub(crate) fn connect(
        destination: &ResolvedDestination,
        connect_timeout: Duration,
        known_hosts_store: Option<&Path>,
    ) -> Result<Self> {
        let host = destination.host.clone();
        let username = destination.username.clone();
        let credential = destination.credential.clone();
        let port = destination.port;
        let store = known_hosts_store
            .map(Path::to_path_buf)
            .or_else(known_hosts::path_in_config_directory)
            .ok_or(TransferError::KnownHostsStoreUnavailable)?;
        let remembered = known_hosts::remembered_keys(&store, &host, port)?;
        let outcome = Arc::new(StdMutex::new(HostKeyCheck::Pending));
        let handler = HostKeyCheckingHandler {
            remembered,
            outcome: outcome.clone(),
        };
        SFTP_RUNTIME.block_on(async move {
            let mut session = tokio::time::timeout(
                connect_timeout,
                russh::client::connect(
                    Arc::new(russh::client::Config::default()),
                    (host.as_str(), port),
                    handler,
                ),
            )
            .await
            .map_err(|_| TransferError::HostUnreachable { host: host.clone() })?
            .map_err(|_| host_key_failure(&outcome, &host))?;
            if !matches!(&*lock_verdict(&outcome), HostKeyCheck::Matched) {
                return Err(host_key_failure(&outcome, &host));
            }
            authenticate(&mut session, &username, &credential, &host).await?;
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

fn host_key_failure(outcome: &Arc<StdMutex<HostKeyCheck>>, host: &str) -> TransferError {
    match &*lock_verdict(outcome) {
        HostKeyCheck::Changed {
            remembered,
            presented,
        } => TransferError::HostKeyChanged {
            host: host.into(),
            remembered_fingerprint: known_hosts::fingerprint_of(remembered),
            presented_fingerprint: known_hosts::fingerprint_of(presented),
            presented_key: presented.to_openssh().unwrap_or_default(),
        },
        HostKeyCheck::FirstUse { key } => TransferError::HostKeyNotTrusted {
            host: host.into(),
            presented_fingerprint: known_hosts::fingerprint_of(key),
            presented_key: key.to_openssh().unwrap_or_default(),
        },
        HostKeyCheck::Matched | HostKeyCheck::Pending => {
            TransferError::HostUnreachable { host: host.into() }
        }
    }
}

async fn authenticate(
    session: &mut russh::client::Handle<HostKeyCheckingHandler>,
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

    fn remove_file(&mut self, remote_path: &str) -> Result<()> {
        let host = self.host.clone();
        let sftp = &self.sftp;
        SFTP_RUNTIME.block_on(async {
            sftp.remove_file(remote_path)
                .await
                .map_err(|failure| map_sftp_error(failure, &host))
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
