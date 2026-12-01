use std::fs::File;
use std::io::{Read as _, Write as _};
use std::net::ToSocketAddrs as _;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use suppaftp::types::FileType;
use suppaftp::{FtpError, FtpStream, RustlsFtpStream, Status};

use crate::keychain;
use crate::transport::Transport;
use crate::{Credential, Protocol, ResolvedDestination, Result, TransferError};

const CHUNK_SIZE: usize = 64 * 1024;
const ACTIVE_MODE_ACCEPT_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct FtpTransport {
    host: String,
    connection: FtpConnection,
}

enum FtpConnection {
    Plain(FtpStream),
    Secure(RustlsFtpStream),
}

static WEBPKI_CLIENT_CONFIG: LazyLock<Arc<suppaftp::rustls::ClientConfig>> = LazyLock::new(|| {
    let mut roots = suppaftp::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = suppaftp::rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
});

impl FtpConnection {
    fn login(&mut self, username: &str, password: &str) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(stream) => stream.login(username, password),
            Self::Secure(stream) => stream.login(username, password),
        }
    }

    fn set_binary_transfer_type(&mut self) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(stream) => stream.transfer_type(FileType::Binary),
            Self::Secure(stream) => stream.transfer_type(FileType::Binary),
        }
    }

    fn cwd(&mut self, path: &str) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(stream) => stream.cwd(path),
            Self::Secure(stream) => stream.cwd(path),
        }
    }

    fn mkdir(&mut self, path: &str) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(stream) => stream.mkdir(path),
            Self::Secure(stream) => stream.mkdir(path),
        }
    }

    fn size(&mut self, path: &str) -> suppaftp::FtpResult<usize> {
        match self {
            Self::Plain(stream) => stream.size(path),
            Self::Secure(stream) => stream.size(path),
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(stream) => stream.rename(from, to),
            Self::Secure(stream) => stream.rename(from, to),
        }
    }
}

impl FtpTransport {
    pub(crate) fn connect(
        destination: &ResolvedDestination,
        connect_timeout: Duration,
    ) -> Result<Self> {
        let socket_address = (destination.host.as_str(), destination.port)
            .to_socket_addrs()
            .map_err(|_| TransferError::HostUnreachable {
                host: destination.host.clone(),
            })?
            .next()
            .ok_or(TransferError::HostUnreachable {
                host: destination.host.clone(),
            })?;
        let mut connection = match destination.protocol {
            Protocol::Ftps => {
                let mut stream = RustlsFtpStream::connect_timeout(socket_address, connect_timeout)
                    .map_err(|failure| map_ftp_error(failure, &destination.host))?;
                if !destination.passive_mode {
                    stream = stream.active_mode(ACTIVE_MODE_ACCEPT_TIMEOUT);
                }
                let connector = suppaftp::RustlsConnector::from(WEBPKI_CLIENT_CONFIG.clone());
                FtpConnection::Secure(
                    stream
                        .into_secure(connector, &destination.host)
                        .map_err(|failure| map_ftp_error(failure, &destination.host))?,
                )
            }
            Protocol::Ftp => {
                let mut stream = FtpStream::connect_timeout(socket_address, connect_timeout)
                    .map_err(|failure| map_ftp_error(failure, &destination.host))?;
                if !destination.passive_mode {
                    stream = stream.active_mode(ACTIVE_MODE_ACCEPT_TIMEOUT);
                }
                FtpConnection::Plain(stream)
            }
            _ => unreachable!("connect_transport routes SFTP to the SFTP transport"),
        };
        let password = match &destination.credential {
            Credential::Password(password) => password.clone(),
            Credential::Keychain { account } => keychain::password(account)?,
            Credential::KeyFile { .. } => {
                return Err(TransferError::KeyFileUnsupported {
                    protocol: "an FTP destination",
                });
            }
        };
        match connection.login(&destination.username, &password) {
            Ok(()) => {}
            Err(FtpError::UnexpectedResponse(response))
                if response.status == Status::NotLoggedIn =>
            {
                return Err(TransferError::LoginRefused {
                    username: destination.username.clone(),
                    host: destination.host.clone(),
                });
            }
            Err(failure) => return Err(map_ftp_error(failure, &destination.host)),
        }
        connection
            .set_binary_transfer_type()
            .map_err(|failure| map_ftp_error(failure, &destination.host))?;
        Ok(Self {
            host: destination.host.clone(),
            connection,
        })
    }
}

impl Transport for FtpTransport {
    fn ensure_remote_directory(&mut self, remote_directory: &str) -> Result<()> {
        if remote_directory.is_empty() {
            return Ok(());
        }
        let absolute = remote_directory.starts_with('/');
        if absolute {
            let _ = self.connection.cwd("/");
        }
        let mut walked = String::new();
        for segment in remote_directory
            .split('/')
            .filter(|segment| !segment.is_empty())
        {
            if !walked.is_empty() {
                walked.push('/');
            }
            walked.push_str(segment);
            let candidate = if absolute {
                format!("/{walked}")
            } else {
                walked.clone()
            };
            if self.connection.cwd(&candidate).is_ok() {
                continue;
            }
            match self.connection.mkdir(&candidate) {
                Ok(()) => {}
                Err(_) if self.connection.cwd(&candidate).is_ok() => {}
                Err(failure) => {
                    return Err(TransferError::RemoteDirectoryUncreatable {
                        path: candidate,
                        message: map_ftp_error(failure, &self.host).to_string(),
                    });
                }
            }
        }
        Ok(())
    }

    fn remote_file_size(&mut self, remote_path: &str) -> Result<Option<u64>> {
        match self.connection.size(remote_path) {
            Ok(size) => Ok(Some(size as u64)),
            Err(FtpError::UnexpectedResponse(response))
                if response.status == Status::FileUnavailable =>
            {
                Ok(None)
            }
            Err(failure) => Err(map_ftp_error(failure, &self.host)),
        }
    }

    fn upload_file(
        &mut self,
        source: &mut File,
        remote_path: &str,
        offset: u64,
        on_chunk: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        match &mut self.connection {
            FtpConnection::Plain(stream) => {
                write_chunks(stream, source, remote_path, &self.host, offset, on_chunk)
            }
            FtpConnection::Secure(stream) => {
                write_chunks(stream, source, remote_path, &self.host, offset, on_chunk)
            }
        }
    }

    fn rename_file(&mut self, from: &str, to: &str) -> Result<()> {
        match self.connection.rename(from, to) {
            Ok(()) => Ok(()),
            Err(failure) => Err(TransferError::RemoteRenameFailed {
                from: from.into(),
                to: to.into(),
                message: map_ftp_error(failure, &self.host).to_string(),
            }),
        }
    }
}

fn write_chunks(
    stream: &mut suppaftp::ImplFtpStream<impl suppaftp::TlsStream>,
    source: &mut File,
    remote_path: &str,
    host: &str,
    offset: u64,
    on_chunk: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<()> {
    if offset > 0 {
        stream
            .resume_transfer(offset as usize)
            .map_err(|failure| map_ftp_error(failure, host))?;
    }
    let mut upload = stream
        .put_with_stream(remote_path)
        .map_err(|failure| map_ftp_error(failure, host))?;
    let mut buffer = [0u8; CHUNK_SIZE];
    let mut bytes_sent = offset;
    loop {
        let read_bytes = source.read(&mut buffer)?;
        if read_bytes == 0 {
            break;
        }
        upload
            .write_all(&buffer[..read_bytes])
            .map_err(|_| TransferError::ConnectionDropped { host: host.into() })?;
        bytes_sent += read_bytes as u64;
        on_chunk(bytes_sent)?;
    }
    upload
        .finish()
        .map_err(|failure| map_ftp_error(failure, host))?;
    Ok(())
}

fn map_ftp_error(failure: FtpError, host: &str) -> TransferError {
    match failure {
        FtpError::ConnectionError(io_failure)
            if matches!(
                io_failure.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::HostUnreachable
                    | std::io::ErrorKind::NetworkUnreachable
            ) =>
        {
            TransferError::HostUnreachable { host: host.into() }
        }
        FtpError::ConnectionError(_) => TransferError::ConnectionDropped { host: host.into() },
        FtpError::UnexpectedResponse(response) => match response.status {
            Status::ExceededStorage | Status::RequestedActionNotTaken => {
                TransferError::RemoteDiskFull
            }
            _ => TransferError::ServerRejected {
                message: response.as_string().unwrap_or_default(),
            },
        },
        FtpError::SecureError(message) => TransferError::ServerRejected { message },
        FtpError::BadResponse => TransferError::ServerRejected {
            message: "malformed response".into(),
        },
        FtpError::InvalidAddress(_) => TransferError::HostUnreachable { host: host.into() },
        FtpError::DataConnectionAlreadyOpen => {
            TransferError::ConnectionDropped { host: host.into() }
        }
    }
}
