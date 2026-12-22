use std::fs::File;
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use russh::keys::PrivateKeyWithHashAlg;
use russh::keys::ssh_key::PublicKey;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::{Config as SftpConfig, SftpSession};
use russh_sftp::protocol::{OpenFlags, StatusCode};
use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use crate::keychain;
use crate::server_wait::ServerWait;
use crate::transport::Transport;
use crate::{Credential, ResolvedDestination, Result, TransferError, known_hosts};

const CHUNK_SIZE: usize = 64 * 1024;
// `ServerWait` times every request. The library's own limit counts from when a request is queued
// behind others, so it would cut a slow upload that is still moving.
const LIBRARY_REQUEST_TIMEOUT_SECONDS: u64 = u32::MAX as u64;
// Saying goodbye only queues a message, which blocks only when the connection is already stuck.
const DISCONNECT_TIMEOUT: Duration = Duration::from_millis(200);
// What ENOSPC, EDQUOT and their Windows counterpart read like in servers that pass the reason on.
const FULL_DISK_WORDS: [&str; 4] = ["no space", "not enough space", "disk full", "quota"];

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
    server_wait: ServerWait,
    host: String,
    session: russh::client::Handle<HostKeyCheckingHandler>,
    sftp: SftpSession,
}

impl SftpTransport {
    pub(crate) fn connect(
        destination: &ResolvedDestination,
        server_wait: ServerWait,
        known_hosts_store: Option<&Path>,
    ) -> Result<Self> {
        let host = destination.host.clone();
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
        let stream = server_wait.connection(TcpStream::connect((host.as_str(), port)))?;
        let mut session = server_wait
            .reply(
                "the SSH handshake",
                russh::client::connect_stream(
                    Arc::new(russh::client::Config::default()),
                    stream,
                    handler,
                ),
            )?
            .map_err(|failure| match failure {
                // Unlike an unreachable server, waiting cannot fix this.
                russh::Error::NoCommonAlgo { .. } => TransferError::ServerRejected {
                    message: failure.to_string(),
                },
                _ => host_key_failure(&outcome, &host),
            })?;
        if !matches!(&*lock_verdict(&outcome), HostKeyCheck::Matched) {
            return Err(host_key_failure(&outcome, &host));
        }
        authenticate(&mut session, destination, &server_wait)?;
        server_wait.note_login();
        let sftp = start_sftp_subsystem(&session, &server_wait, &host)?;
        Ok(Self {
            server_wait,
            host,
            session,
            sftp,
        })
    }
}

fn start_sftp_subsystem(
    session: &russh::client::Handle<HostKeyCheckingHandler>,
    server_wait: &ServerWait,
    host: &str,
) -> Result<SftpSession> {
    const AWAITED: &str = "the SFTP subsystem";
    let dropped = || TransferError::ConnectionDropped { host: host.into() };
    let channel = server_wait
        .reply(AWAITED, session.channel_open_session())?
        .map_err(|_| dropped())?;
    server_wait
        .reply(AWAITED, channel.request_subsystem(true, "sftp"))?
        .map_err(|_| dropped())?;
    let config = SftpConfig {
        request_timeout_secs: LIBRARY_REQUEST_TIMEOUT_SECONDS,
        ..SftpConfig::default()
    };
    server_wait
        .reply(AWAITED, async {
            SftpSession::new_with_config(channel.into_stream(), config).await
        })?
        .map_err(|failure| map_sftp_error(failure, host))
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

fn authenticate(
    session: &mut russh::client::Handle<HostKeyCheckingHandler>,
    destination: &ResolvedDestination,
    server_wait: &ServerWait,
) -> Result<()> {
    const AWAITED: &str = "the authentication";
    let username = destination.username.clone();
    let authentication = match &destination.credential {
        Credential::Password(password) => server_wait.reply(
            AWAITED,
            session.authenticate_password(username, password.expose()),
        )?,
        Credential::Keychain { account } => {
            let password = keychain::password(account)?;
            server_wait.reply(AWAITED, session.authenticate_password(username, password))?
        }
        Credential::KeyFile { path } => {
            let private_key = russh::keys::load_secret_key(path, None).map_err(|failure| {
                TransferError::KeyFileUnreadable {
                    path: path.display().to_string(),
                    message: failure.to_string(),
                }
            })?;
            let key = PrivateKeyWithHashAlg::new(Arc::new(private_key), None);
            server_wait.reply(AWAITED, session.authenticate_publickey(username, key))?
        }
    };
    match authentication {
        Ok(authenticated) if authenticated.success() => Ok(()),
        Ok(_) => Err(TransferError::LoginRefused {
            username: destination.username.clone(),
            host: destination.host.clone(),
        }),
        Err(_) => Err(TransferError::ConnectionDropped {
            host: destination.host.clone(),
        }),
    }
}

impl Transport for SftpTransport {
    fn ensure_remote_directory(&mut self, remote_directory: &str) -> Result<()> {
        const AWAITED: &str = "the remote directory";
        let absolute = remote_directory.starts_with('/');
        let mut walked = String::new();
        for segment in remote_directory
            .split('/')
            .filter(|segment| !segment.is_empty())
        {
            if walked.is_empty() {
                walked = if absolute {
                    format!("/{segment}")
                } else {
                    segment.into()
                };
            } else {
                walked = format!("{walked}/{segment}");
            }
            let created = self
                .server_wait
                .reply(AWAITED, self.sftp.create_dir(&walked))?;
            if let Err(failure) = created {
                let exists = self
                    .server_wait
                    .reply(AWAITED, self.sftp.try_exists(&walked))?
                    .map_err(|lookup_failure| map_sftp_error(lookup_failure, &self.host))?;
                if !exists {
                    return Err(TransferError::RemoteDirectoryUncreatable {
                        path: walked,
                        message: map_sftp_error(failure, &self.host).to_string(),
                    });
                }
            }
        }
        Ok(())
    }

    fn remote_file_size(&mut self, remote_path: &str) -> Result<Option<u64>> {
        match self
            .server_wait
            .reply("the file size", self.sftp.metadata(remote_path))?
        {
            Ok(metadata) => Ok(Some(metadata.size.unwrap_or(0))),
            Err(failure) if is_no_such_file(&failure) => Ok(None),
            Err(failure) => Err(map_sftp_error(failure, &self.host)),
        }
    }

    fn upload_file(
        &mut self,
        source: &mut File,
        remote_path: &str,
        offset: u64,
        on_chunk: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        const AWAITED: &str = "the upload to continue";
        let dropped = || TransferError::ConnectionDropped {
            host: self.host.clone(),
        };
        let flags = if offset == 0 {
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE
        } else {
            OpenFlags::CREATE | OpenFlags::WRITE
        };
        let mut remote_file = self
            .server_wait
            .reply(
                "the upload to start",
                self.sftp.open_with_flags(remote_path, flags),
            )?
            .map_err(|failure| map_sftp_error(failure, &self.host))?;
        if offset > 0 {
            self.server_wait
                .reply(AWAITED, remote_file.seek(std::io::SeekFrom::Start(offset)))?
                .map_err(|_| dropped())?;
        }
        let mut buffer = vec![0u8; CHUNK_SIZE];
        let mut bytes_sent = offset;
        loop {
            let read_bytes = source.read(&mut buffer)?;
            if read_bytes == 0 {
                break;
            }
            let mut unsent = &buffer[..read_bytes];
            while !unsent.is_empty() {
                let written = self
                    .server_wait
                    .reply(AWAITED, remote_file.write(unsent))?
                    .map_err(|failure| self.write_failure(failure, remote_path))?;
                unsent = &unsent[written..];
                bytes_sent += written as u64;
                on_chunk(bytes_sent)?;
            }
        }
        self.server_wait
            .confirmation("the upload to be confirmed", remote_file.shutdown())?
            .map_err(|failure| self.write_failure(failure, remote_path))
    }

    fn defer_cancel(&mut self) -> Result<()> {
        self.server_wait.defer_cancel()
    }

    fn remove_file(&mut self, remote_path: &str) -> Result<()> {
        self.server_wait
            .reply("the removal", self.sftp.remove_file(remote_path))?
            .map_err(|failure| map_sftp_error(failure, &self.host))
    }

    fn rename_file(&mut self, from: &str, to: &str) -> Result<()> {
        self.server_wait
            .reply("the rename", self.sftp.rename(from, to))?
            .map_err(|failure| rename_failure(failure, from, to, &self.host))
    }

    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        let replaced = self
            .server_wait
            .reply("the rename", self.sftp.posix_rename(from, to))?
            .map_err(|failure| rename_failure(failure, from, to, &self.host))?;
        match replaced {
            true => Ok(()),
            false => self.rename_file(from, to),
        }
    }
}

impl SftpTransport {
    // russh-sftp keeps a refusal's words but not its status code. Only its own failures, such as
    // a lost connection, carry an `SftpError`.
    fn write_failure(&self, failure: std::io::Error, remote_path: &str) -> TransferError {
        if failure
            .get_ref()
            .is_some_and(|cause| cause.is::<SftpError>())
        {
            return TransferError::ConnectionDropped {
                host: self.host.clone(),
            };
        }
        let message = failure.to_string();
        if names_a_full_disk(&message) {
            return TransferError::RemoteDiskFull;
        }
        match self.has_no_room_for_a_chunk(remote_path) {
            Ok(true) => TransferError::RemoteDiskFull,
            Ok(false) => TransferError::ServerRejected { message },
            Err(failure) => failure,
        }
    }

    // OpenSSH answers a full disk with a bare "Failure", so ask how much room is left.
    fn has_no_room_for_a_chunk(&self, remote_path: &str) -> Result<bool> {
        let space = self
            .server_wait
            .reply("the free space", self.sftp.fs_info(remote_path))?;
        Ok(matches!(space, Ok(Some(space))
            if space.blocks_avail.saturating_mul(space.fragment_size) < CHUNK_SIZE as u64))
    }
}

impl Drop for SftpTransport {
    fn drop(&mut self) {
        let session_disconnect =
            self.session
                .disconnect(russh::Disconnect::ByApplication, "upload finished", "en-US");
        let _ = ServerWait::not_cancelable(&self.host, DISCONNECT_TIMEOUT)
            .reply("the disconnect", session_disconnect);
    }
}

fn names_a_full_disk(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    FULL_DISK_WORDS.iter().any(|words| message.contains(words))
}

fn is_no_such_file(failure: &SftpError) -> bool {
    matches!(
        failure,
        SftpError::Status(status) if status.status_code == StatusCode::NoSuchFile
    )
}

fn rename_failure(failure: SftpError, from: &str, to: &str, host: &str) -> TransferError {
    let failure = map_sftp_error(failure, host);
    if failure.is_retryable() {
        return failure;
    }
    TransferError::RemoteRenameFailed {
        from: from.into(),
        to: to.into(),
        message: failure.to_string(),
    }
}

fn map_sftp_error(failure: SftpError, host: &str) -> TransferError {
    match &failure {
        SftpError::Status(status)
            if !matches!(
                status.status_code,
                StatusCode::ConnectionLost | StatusCode::NoConnection
            ) =>
        {
            TransferError::ServerRejected {
                message: failure.to_string(),
            }
        }
        SftpError::Limited(_) | SftpError::UnexpectedPacket => TransferError::ServerRejected {
            message: failure.to_string(),
        },
        _ => TransferError::ConnectionDropped { host: host.into() },
    }
}
