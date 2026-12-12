use std::fs::File;
use std::io::{Read as _, Write as _};
use std::net::ToSocketAddrs as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use sha2::{Digest as _, Sha256};
use suppaftp::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use suppaftp::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use suppaftp::rustls::{ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme};
use suppaftp::types::FileType;
use suppaftp::{FtpError, FtpStream, Mode, RustlsFtpStream, Status};

use crate::identity::identity_of_certificate;
use crate::keychain;
use crate::transport::Transport;
use crate::{Credential, Protocol, ResolvedDestination, Result, ServerIdentity, TransferError};

const SSH_BANNER_PREFIX: &[u8] = b"SSH-";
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

static WEBPKI_ROOTS: LazyLock<Arc<suppaftp::rustls::RootCertStore>> = LazyLock::new(|| {
    let mut roots = suppaftp::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Arc::new(roots)
});

pub fn ftps_certificate_fingerprint(
    destination: &ResolvedDestination,
    connect_timeout: Duration,
) -> Result<String> {
    ftps_server_identity(destination, connect_timeout).map(|identity| identity.fingerprint)
}

pub fn ftps_server_identity(
    destination: &ResolvedDestination,
    connect_timeout: Duration,
) -> Result<ServerIdentity> {
    if destination.protocol != Protocol::Ftps {
        return Err(TransferError::FingerprintFetchUnsupported {
            protocol: protocol_name(destination.protocol),
        });
    }
    let socket_address = resolve_socket_address(destination)?;
    let presented_certificate = Arc::new(std::sync::Mutex::new(None));
    let mut stream =
        RustlsFtpStream::connect_timeout(socket_address, connect_timeout).map_err(|failure| {
            greeting_failure(failure, destination, socket_address, connect_timeout)
        })?;
    if !destination.passive_mode {
        stream = stream.active_mode(ACTIVE_MODE_ACCEPT_TIMEOUT);
    }
    let connector = suppaftp::RustlsConnector::from(custom_verifier_client_config(Arc::new(
        RecordingCertificateVerifier {
            presented_certificate: presented_certificate.clone(),
        },
    ))?);
    stream
        .into_secure(connector, &destination.host)
        .map_err(|failure| map_ftp_error(failure, &destination.host))?;
    let certificate = match presented_certificate.lock() {
        Ok(certificate) => certificate.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    let certificate = certificate.ok_or(TransferError::ServerCertificateMissing {
        host: destination.host.clone(),
    })?;
    Ok(identity_of_certificate(&certificate))
}

#[derive(Debug)]
struct TrustCheckingVerifier {
    inner: Arc<dyn ServerCertVerifier>,
    rejected: Arc<AtomicBool>,
}

impl TrustCheckingVerifier {
    fn against_the_web_roots() -> Result<Self> {
        let inner = suppaftp::rustls::client::WebPkiServerVerifier::builder_with_provider(
            WEBPKI_ROOTS.clone(),
            ring_provider(),
        )
        .build()
        .map_err(|failure| TransferError::ServerRejected {
            message: failure.to_string(),
        })?;
        Ok(Self {
            inner,
            rejected: Arc::new(AtomicBool::new(false)),
        })
    }
}

impl ServerCertVerifier for TrustCheckingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        let verdict = self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        if verdict.is_err() {
            self.rejected.store(true, Ordering::Relaxed);
        }
        verdict
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

#[derive(Debug)]
struct RecordingCertificateVerifier {
    presented_certificate: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

impl ServerCertVerifier for RecordingCertificateVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        match self.presented_certificate.lock() {
            Ok(mut presented) => *presented = Some(end_entity.as_ref().to_vec()),
            Err(poisoned) => *poisoned.into_inner() = Some(end_entity.as_ref().to_vec()),
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature_with_ring(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature_with_ring(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider_verify_schemes()
    }
}

#[derive(Debug)]
struct PinOutcome {
    expected_fingerprint: [u8; 32],
    presented_fingerprint: std::sync::Mutex<Option<[u8; 32]>>,
}

impl PinOutcome {
    fn saw_a_mismatch(&self) -> bool {
        let presented = match self.presented_fingerprint.lock() {
            Ok(presented) => presented,
            Err(poisoned) => poisoned.into_inner(),
        };
        matches!(*presented, Some(presented) if presented != self.expected_fingerprint)
    }

    fn expected_fingerprint_hex(&self) -> String {
        self.expected_fingerprint
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

#[derive(Debug)]
struct PinnedCertificateVerifier {
    pin: Arc<PinOutcome>,
}

impl PinnedCertificateVerifier {
    fn pinned(fingerprint: &str) -> Result<Self> {
        let expected_fingerprint = parse_sha256_fingerprint(fingerprint).ok_or(
            TransferError::PinnedCertificateInvalid {
                name: String::new(),
                fingerprint: fingerprint.into(),
            },
        )?;
        Ok(Self {
            pin: Arc::new(PinOutcome {
                expected_fingerprint,
                presented_fingerprint: std::sync::Mutex::new(None),
            }),
        })
    }
}

impl ServerCertVerifier for PinnedCertificateVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        let presented_fingerprint = sha256_digest(end_entity.as_ref());
        match self.pin.presented_fingerprint.lock() {
            Ok(mut presented) => *presented = Some(presented_fingerprint),
            Err(poisoned) => *poisoned.into_inner() = Some(presented_fingerprint),
        }
        if presented_fingerprint == self.pin.expected_fingerprint {
            return Ok(ServerCertVerified::assertion());
        }
        Err(TlsError::General(
            "the server certificate does not match the pinned fingerprint".into(),
        ))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature_with_ring(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature_with_ring(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider_verify_schemes()
    }
}

fn custom_verifier_client_config(
    verifier: Arc<dyn ServerCertVerifier>,
) -> Result<Arc<ClientConfig>> {
    let config = ClientConfig::builder_with_provider(ring_provider())
        .with_safe_default_protocol_versions()
        .map_err(|failure| TransferError::ServerRejected {
            message: failure.to_string(),
        })?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

fn ring_provider() -> Arc<suppaftp::rustls::crypto::CryptoProvider> {
    suppaftp::rustls::crypto::ring::default_provider().into()
}

fn ring_signature_algorithms() -> suppaftp::rustls::crypto::WebPkiSupportedAlgorithms {
    suppaftp::rustls::crypto::ring::default_provider().signature_verification_algorithms
}

fn verify_tls12_signature_with_ring(
    message: &[u8],
    certificate: &CertificateDer<'_>,
    signature: &DigitallySignedStruct,
) -> std::result::Result<HandshakeSignatureValid, TlsError> {
    suppaftp::rustls::crypto::verify_tls12_signature(
        message,
        certificate,
        signature,
        &ring_signature_algorithms(),
    )
}

fn verify_tls13_signature_with_ring(
    message: &[u8],
    certificate: &CertificateDer<'_>,
    signature: &DigitallySignedStruct,
) -> std::result::Result<HandshakeSignatureValid, TlsError> {
    suppaftp::rustls::crypto::verify_tls13_signature(
        message,
        certificate,
        signature,
        &ring_signature_algorithms(),
    )
}

fn provider_verify_schemes() -> Vec<SignatureScheme> {
    ring_signature_algorithms()
        .mapping
        .iter()
        .map(|(scheme, _)| *scheme)
        .collect()
}

fn secure_failure(
    failure: FtpError,
    destination: &ResolvedDestination,
    pin_outcome: Option<&PinOutcome>,
    rejected_by_the_web_roots: Option<&AtomicBool>,
) -> TransferError {
    if let Some(pin) = pin_outcome.filter(|pin| pin.saw_a_mismatch()) {
        return TransferError::PinnedCertificateMismatch {
            host: destination.host.clone(),
            expected_fingerprint: pin.expected_fingerprint_hex(),
        };
    }
    match rejected_by_the_web_roots.is_some_and(|rejected| rejected.load(Ordering::Relaxed)) {
        true => TransferError::CertificateNotTrusted {
            host: destination.host.clone(),
        },
        false => map_ftp_error(failure, &destination.host),
    }
}

fn greeting_failure(
    failure: FtpError,
    destination: &ResolvedDestination,
    socket_address: std::net::SocketAddr,
    connect_timeout: Duration,
) -> TransferError {
    match failure {
        FtpError::BadResponse if greets_with_ssh(socket_address, connect_timeout) => {
            TransferError::PortSpeaksSsh {
                port: destination.port,
            }
        }
        other => map_ftp_error(other, &destination.host),
    }
}

fn greets_with_ssh(socket_address: std::net::SocketAddr, connect_timeout: Duration) -> bool {
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&socket_address, connect_timeout)
    else {
        return false;
    };
    let mut greeting = [0u8; SSH_BANNER_PREFIX.len()];
    stream.set_read_timeout(Some(connect_timeout)).is_ok()
        && stream.read_exact(&mut greeting).is_ok()
        && is_ssh_banner(&greeting)
}

fn is_ssh_banner(greeting: &[u8]) -> bool {
    greeting.starts_with(SSH_BANNER_PREFIX)
}

fn protocol_name(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Ftp => "ftp",
        Protocol::Ftps => "ftps",
        Protocol::Sftp => "sftp",
    }
}

fn resolve_socket_address(destination: &ResolvedDestination) -> Result<std::net::SocketAddr> {
    (destination.host.as_str(), destination.port)
        .to_socket_addrs()
        .map_err(|_| TransferError::HostUnreachable {
            host: destination.host.clone(),
        })?
        .next()
        .ok_or(TransferError::HostUnreachable {
            host: destination.host.clone(),
        })
}

fn parse_sha256_fingerprint(fingerprint: &str) -> Option<[u8; 32]> {
    let mut digest = [0u8; 32];
    for (index, digest_byte) in digest.iter_mut().enumerate() {
        let byte = fingerprint.get(2 * index..2 * index + 2)?;
        *digest_byte = u8::from_str_radix(byte, 16).ok()?;
    }
    Some(digest)
}

fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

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

    fn pwd(&mut self) -> suppaftp::FtpResult<String> {
        match self {
            Self::Plain(stream) => stream.pwd(),
            Self::Secure(stream) => stream.pwd(),
        }
    }

    fn mkdir(&mut self, path: &str) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(stream) => stream.mkdir(path),
            Self::Secure(stream) => stream.mkdir(path),
        }
    }

    fn list(&mut self, directory: Option<&str>) -> suppaftp::FtpResult<Vec<String>> {
        match self {
            Self::Plain(stream) => stream.list(directory),
            Self::Secure(stream) => stream.list(directory),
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

    fn remove(&mut self, path: &str) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(stream) => stream.rm(path),
            Self::Secure(stream) => stream.rm(path),
        }
    }
}

impl FtpTransport {
    pub(crate) fn connect(
        destination: &ResolvedDestination,
        connect_timeout: Duration,
    ) -> Result<Self> {
        let socket_address = resolve_socket_address(destination)?;
        let mut connection = match destination.protocol {
            Protocol::Ftps => {
                let mut stream = RustlsFtpStream::connect_timeout(socket_address, connect_timeout)
                    .map_err(|failure| {
                        greeting_failure(failure, destination, socket_address, connect_timeout)
                    })?;
                stream = with_data_mode(stream, destination.passive_mode, socket_address);
                let (connector, pin_outcome, rejected_by_the_web_roots) =
                    match &destination.pinned_certificate {
                        Some(fingerprint) => {
                            let verifier = PinnedCertificateVerifier::pinned(fingerprint)?;
                            let pin_outcome = verifier.pin.clone();
                            let config = custom_verifier_client_config(Arc::new(verifier))?;
                            (
                                suppaftp::RustlsConnector::from(config),
                                Some(pin_outcome),
                                None,
                            )
                        }
                        None => {
                            let verifier = TrustCheckingVerifier::against_the_web_roots()?;
                            let rejected = verifier.rejected.clone();
                            let config = custom_verifier_client_config(Arc::new(verifier))?;
                            (
                                suppaftp::RustlsConnector::from(config),
                                None,
                                Some(rejected),
                            )
                        }
                    };
                match stream.into_secure(connector, &destination.host) {
                    Ok(secure_stream) => FtpConnection::Secure(secure_stream),
                    Err(failure) => {
                        return Err(secure_failure(
                            failure,
                            destination,
                            pin_outcome.as_deref(),
                            rejected_by_the_web_roots.as_deref(),
                        ));
                    }
                }
            }
            Protocol::Ftp => {
                let stream = FtpStream::connect_timeout(socket_address, connect_timeout).map_err(
                    |failure| {
                        greeting_failure(failure, destination, socket_address, connect_timeout)
                    },
                )?;
                let stream = with_data_mode(stream, destination.passive_mode, socket_address);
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
        let login_directory = self
            .connection
            .pwd()
            .map_err(|failure| map_ftp_error(failure, &self.host))?;
        let absolute = absolute_remote_directory(&login_directory, remote_directory);
        let created = self.create_each_missing_segment(&absolute);
        let returned = self
            .connection
            .cwd(&login_directory)
            .map_err(|failure| map_ftp_error(failure, &self.host));
        created.and(returned)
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

    fn remove_file(&mut self, remote_path: &str) -> Result<()> {
        self.connection
            .remove(remote_path)
            .map_err(|failure| map_ftp_error(failure, &self.host))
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

    fn verify_data_channel(&mut self, remote_directory: &str) -> Result<()> {
        let directory = (!remote_directory.is_empty()).then_some(remote_directory);
        self.connection
            .list(directory)
            .map(drop)
            .map_err(|failure| map_ftp_error(failure, &self.host))
    }
}

impl FtpTransport {
    fn create_each_missing_segment(&mut self, absolute_directory: &str) -> Result<()> {
        let mut walked = String::new();
        for segment in absolute_directory
            .split('/')
            .filter(|segment| !segment.is_empty())
        {
            walked.push('/');
            walked.push_str(segment);
            if self.connection.cwd(&walked).is_ok() {
                continue;
            }
            match self.connection.mkdir(&walked) {
                Ok(()) => {}
                Err(_) if self.connection.cwd(&walked).is_ok() => {}
                Err(failure) => {
                    return Err(TransferError::RemoteDirectoryUncreatable {
                        path: walked,
                        message: map_ftp_error(failure, &self.host).to_string(),
                    });
                }
            }
        }
        Ok(())
    }
}

fn absolute_remote_directory(login_directory: &str, remote_directory: &str) -> String {
    match remote_directory.starts_with('/') {
        true => remote_directory.to_owned(),
        false => format!(
            "{}/{}",
            login_directory.trim_end_matches('/'),
            remote_directory
        ),
    }
}

fn with_data_mode<S: suppaftp::TlsStream>(
    mut stream: suppaftp::ImplFtpStream<S>,
    passive_mode: bool,
    socket_address: std::net::SocketAddr,
) -> suppaftp::ImplFtpStream<S> {
    match (passive_mode, socket_address.is_ipv6()) {
        (false, _) => stream.active_mode(ACTIVE_MODE_ACCEPT_TIMEOUT),
        (true, true) => {
            stream.set_mode(Mode::ExtendedPassive);
            stream
        }
        (true, false) => stream,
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
