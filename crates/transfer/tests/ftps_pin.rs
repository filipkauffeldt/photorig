use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest as _, Sha256};
use suppaftp::tokio_rustls::rustls::pki_types::PrivateKeyDer;
use suppaftp::tokio_rustls::rustls::server::{ClientHello, ResolvesServerCert};
use suppaftp::tokio_rustls::rustls::sign::CertifiedKey;
use suppaftp::tokio_rustls::rustls::{ServerConfig, ServerConnection, StreamOwned};

use photorig_transfer::{
    Credential, IfExists, JobId, Protocol, QueueOptions, ResolvedDestination, TrustProblem,
    UploadEvent, UploadJob, UploadQueue, ftps_certificate_fingerprint, ftps_server_identity,
    test_connection,
};

const CONTROL_READ_TIMEOUT: Duration = Duration::from_secs(30);

struct TestCertificate {
    fingerprint: String,
    server_config: Arc<ServerConfig>,
}

fn generate_certificate() -> TestCertificate {
    certificate_served_by(&generate_self_signed())
}

fn generate_self_signed() -> rcgen::CertifiedKey<rcgen::KeyPair> {
    rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])
        .expect("generating a self-signed certificate")
}

fn certificate_served_by(certified_key: &rcgen::CertifiedKey<rcgen::KeyPair>) -> TestCertificate {
    let certificate = certified_key.cert.der().clone();
    let private_key = PrivateKeyDer::Pkcs8(certified_key.signing_key.serialize_der().into());
    let server_config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], private_key)
        .expect("building the test server config");
    TestCertificate {
        fingerprint: sha256_hex(certificate.as_ref()),
        server_config: Arc::new(server_config),
    }
}

#[derive(Debug)]
struct StolenCertificateWithForeignKey {
    certified_key: Arc<CertifiedKey>,
}

impl ResolvesServerCert for StolenCertificateWithForeignKey {
    fn resolve(&self, _client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.certified_key.clone())
    }
}

fn generate_impostor_presenting(genuine: &rcgen::CertifiedKey<rcgen::KeyPair>) -> TestCertificate {
    let impostor_key = rcgen::KeyPair::generate().expect("generating the impostor's own key");
    let impostor_signing_key = suppaftp::tokio_rustls::rustls::crypto::ring::default_provider()
        .key_provider
        .load_private_key(PrivateKeyDer::Pkcs8(impostor_key.serialize_der().into()))
        .expect("loading the impostor's key");
    let stolen_certificate = genuine.cert.der().clone();
    let certified_key = CertifiedKey::new(vec![stolen_certificate.clone()], impostor_signing_key);
    let server_config = ServerConfig::builder()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(StolenCertificateWithForeignKey {
            certified_key: Arc::new(certified_key),
        }));
    TestCertificate {
        fingerprint: sha256_hex(stolen_certificate.as_ref()),
        server_config: Arc::new(server_config),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn spawn_ftps_server(root: &Path, certificate: &TestCertificate) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binding the FTPS control listener");
    let address = listener
        .local_addr()
        .expect("reading the FTPS control listener address");
    let server_certificate = Arc::new(TestCertificate {
        fingerprint: certificate.fingerprint.clone(),
        server_config: certificate.server_config.clone(),
    });
    let server_root = root.to_path_buf();
    std::thread::spawn(move || {
        for control in listener.incoming() {
            let Ok(control) = control else { break };
            let session = FtpsSession {
                certificate: server_certificate.clone(),
                root: server_root.clone(),
            };
            std::thread::spawn(move || session.handle_control(control));
        }
    });
    address
}

struct FtpsSession {
    certificate: Arc<TestCertificate>,
    root: PathBuf,
}

impl FtpsSession {
    fn handle_control(&self, plain_control: TcpStream) {
        let _ = plain_control.set_read_timeout(Some(CONTROL_READ_TIMEOUT));
        let mut plain_writer = plain_control
            .try_clone()
            .expect("cloning the control stream");
        plain_writer
            .write_all(b"220 test FTPS server\r\n")
            .expect("writing the greeting");
        let plain_reader = BufReader::new(plain_control);
        let requested_tls = plain_reader
            .lines()
            .map_while(|line| line.ok())
            .any(|line| {
                line.trim() == "AUTH TLS"
                    || plain_writer
                        .write_all(b"502 secure the connection first\r\n")
                        .is_err()
            });
        if !requested_tls {
            return;
        }
        plain_writer
            .write_all(b"234 AUTH TLS ok\r\n")
            .expect("accepting AUTH TLS");
        let mut control = TlsLineChannel::new(
            wrap_server_tls(plain_writer, &self.certificate.server_config)
                .expect("the control TLS handshake"),
        );
        let mut pending_data_listener: Option<TcpListener> = None;
        let mut rename_source: Option<String> = None;
        while let Some(line) = control.read_line() {
            let trimmed = line.trim().to_owned();
            let (command, argument) = match trimmed.split_once(' ') {
                Some((command, argument)) => (command.to_owned(), argument.trim().to_owned()),
                None => (trimmed, String::new()),
            };
            match command.as_str() {
                "USER" => control.reply("331 password needed"),
                "PASS" => control.reply("230 logged in"),
                "PBSZ" => control.reply("200 ok"),
                "PROT" => control.reply("200 ok"),
                "TYPE" => control.reply("200 ok"),
                "SYST" => control.reply("215 UNIX Type: L8"),
                "NOOP" => control.reply("200 ok"),
                "PWD" => control.reply("257 \"/\""),
                "CWD" => control.reply("250 ok"),
                "MKD" => {
                    std::fs::create_dir_all(self.remote_path(&argument)).ok();
                    control.reply("257 created");
                }
                "SIZE" => control.reply("550 no such file"),
                "PASV" => {
                    let data_listener =
                        TcpListener::bind("127.0.0.1:0").expect("binding the data listener");
                    let port = data_listener
                        .local_addr()
                        .expect("reading the data listener address")
                        .port();
                    pending_data_listener = Some(data_listener);
                    control.reply(&format!(
                        "227 Entering Passive Mode (127,0,0,1,{},{})",
                        port / 256,
                        port % 256
                    ));
                }
                "STOR" => {
                    control.reply("150 ready for data");
                    let stored = pending_data_listener.take().is_some_and(|listener| {
                        receive_data_connection(
                            &listener,
                            &self.certificate.server_config,
                            &self.remote_path(&argument),
                        )
                        .is_ok()
                    });
                    control.reply(if stored {
                        "226 stored"
                    } else {
                        "425 data failed"
                    });
                }
                "LIST" => {
                    control.reply("150 ready for data");
                    let listed = pending_data_listener.take().is_some_and(|listener| {
                        send_empty_listing(&listener, &self.certificate.server_config).is_ok()
                    });
                    control.reply(if listed {
                        "226 listed"
                    } else {
                        "425 data failed"
                    });
                }
                "RNFR" => {
                    rename_source = Some(argument);
                    control.reply("350 ready to rename");
                }
                "RNTO" => {
                    let from = rename_source.clone().unwrap_or_default();
                    let renamed =
                        std::fs::rename(self.remote_path(&from), self.remote_path(&argument));
                    control.reply(if renamed.is_ok() {
                        "250 renamed"
                    } else {
                        "550 no"
                    });
                }
                "QUIT" => {
                    control.reply("221 bye");
                    return;
                }
                _ => control.reply("502 not implemented"),
            }
        }
    }

    fn remote_path(&self, remote_path: &str) -> PathBuf {
        self.root.join(remote_path.trim_start_matches('/'))
    }
}

fn receive_data_connection(
    listener: &TcpListener,
    server_config: &Arc<ServerConfig>,
    target: &Path,
) -> std::io::Result<()> {
    let (data_socket, _) = listener.accept()?;
    let mut secure_data = wrap_server_tls(data_socket, server_config)?;
    let mut received = Vec::new();
    secure_data.read_to_end(&mut received)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(target, received)
}

fn send_empty_listing(
    listener: &TcpListener,
    server_config: &Arc<ServerConfig>,
) -> std::io::Result<()> {
    let (data_socket, _) = listener.accept()?;
    let mut secure_data = wrap_server_tls(data_socket, server_config)?;
    secure_data.conn.complete_io(&mut secure_data.sock)?;
    secure_data.conn.send_close_notify();
    secure_data.flush()
}

struct TlsLineChannel {
    stream: StreamOwned<ServerConnection, TcpStream>,
    buffer: Vec<u8>,
}

impl TlsLineChannel {
    fn new(stream: StreamOwned<ServerConnection, TcpStream>) -> Self {
        Self {
            stream,
            buffer: Vec::new(),
        }
    }

    fn read_line(&mut self) -> Option<String> {
        loop {
            if let Some(line_end) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=line_end).collect();
                return Some(String::from_utf8_lossy(&line).trim_end().to_owned());
            }
            let mut chunk = [0u8; 1024];
            let read_bytes = self.stream.read(&mut chunk).ok()?;
            if read_bytes == 0 {
                return None;
            }
            self.buffer.extend_from_slice(&chunk[..read_bytes]);
        }
    }

    fn reply(&mut self, line: &str) {
        let _ = self
            .stream
            .write_all(format!("{line}\r\n").as_bytes())
            .and_then(|_| self.stream.flush());
    }
}

fn wrap_server_tls(
    stream: TcpStream,
    server_config: &Arc<ServerConfig>,
) -> std::io::Result<StreamOwned<ServerConnection, TcpStream>> {
    let connection = ServerConnection::new(server_config.clone())
        .map_err(|failure| std::io::Error::other(failure.to_string()))?;
    Ok(StreamOwned::new(connection, stream))
}

fn ftps_destination(port: u16, pinned_certificate: Option<String>) -> ResolvedDestination {
    ResolvedDestination {
        protocol: Protocol::Ftps,
        host: "127.0.0.1".into(),
        port,
        username: "photographer".into(),
        remote_directory: "/incoming".into(),
        passive_mode: true,
        credential: Credential::Password("correct horse".into()),
        pinned_certificate,
    }
}

fn upload_source_file(directory: &Path) -> PathBuf {
    let target = directory.join("_DSC0001.NEF");
    let mut bytes = Vec::with_capacity(256 * 1024);
    let mut value = 0xA5u8;
    for _ in 0..256 * 1024 {
        bytes.push(value);
        value = value.wrapping_mul(31).wrapping_add(17);
    }
    std::fs::write(&target, bytes).expect("writing a generated file");
    target
}

fn run_one_upload(source: &Path, destination: ResolvedDestination) -> (Vec<UploadEvent>, JobId) {
    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        ..QueueOptions::default()
    };
    let queue = UploadQueue::start_with(events, options);
    let job = queue.enqueue(UploadJob {
        local_path: source.to_path_buf(),
        destination,
        remote_file_name: None,
        if_exists: IfExists::default(),
    });
    let collected = collect_events_until_settled(&event_receiver);
    queue.shutdown();
    (collected, job)
}

fn collect_events_until_settled(
    events: &std::sync::mpsc::Receiver<UploadEvent>,
) -> Vec<UploadEvent> {
    let mut collected = Vec::new();
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(60))
            .expect("an upload event arrives");
        let settled = matches!(
            event,
            UploadEvent::Succeeded { .. }
                | UploadEvent::Failed { .. }
                | UploadEvent::Canceled { .. }
        );
        collected.push(event);
        if settled {
            return collected;
        }
    }
}

fn assert_succeeded(events: &[UploadEvent], expected: JobId) {
    assert!(
        events.iter().any(|event| matches!(
            event,
            UploadEvent::Succeeded { job, .. } if *job == expected
        )),
        "expected a Succeeded event for job {expected:?} in {events:?}"
    );
}

fn failure_reason_of(events: &[UploadEvent]) -> String {
    let failure = events
        .iter()
        .find(|event| matches!(event, UploadEvent::Failed { .. }))
        .expect("a Failed event");
    let UploadEvent::Failed { reason, .. } = failure else {
        unreachable!("the find matched a Failed event")
    };
    reason.clone()
}

#[test]
fn the_servers_certificate_fingerprint_can_be_fetched() {
    let directory = tempfile::tempdir().unwrap();
    let certificate = generate_certificate();
    let address = spawn_ftps_server(directory.path(), &certificate);

    let fetched = ftps_certificate_fingerprint(
        &ftps_destination(address.port(), None),
        Duration::from_secs(10),
    )
    .expect("fetching the certificate fingerprint");

    assert_eq!(fetched, certificate.fingerprint);
    assert_eq!(fetched.len(), 64);
}

#[test]
fn a_pinned_certificate_is_accepted_for_upload() {
    let directory = tempfile::tempdir().unwrap();
    let certificate = generate_certificate();
    let address = spawn_ftps_server(directory.path(), &certificate);
    let source = upload_source_file(directory.path());

    let (collected, job) = run_one_upload(
        &source,
        ftps_destination(address.port(), Some(certificate.fingerprint.clone())),
    );

    assert_succeeded(&collected, job);
    let uploaded = directory
        .path()
        .join("incoming")
        .join(source.file_name().unwrap());
    assert!(uploaded.is_file(), "the uploaded file should exist");
}

#[test]
fn a_mismatching_pinned_certificate_fails_the_upload_without_retrying() {
    let directory = tempfile::tempdir().unwrap();
    let certificate = generate_certificate();
    let address = spawn_ftps_server(directory.path(), &certificate);
    let wrong_pin = generate_certificate().fingerprint;
    let source = upload_source_file(directory.path());

    let (collected, _job) =
        run_one_upload(&source, ftps_destination(address.port(), Some(wrong_pin)));

    let reason = failure_reason_of(&collected);
    assert!(
        reason.contains("does not match the pinned fingerprint"),
        "unexpected failure reason {reason:?}"
    );
    assert_eq!(
        collected
            .iter()
            .filter(|event| matches!(event, UploadEvent::Retrying { .. }))
            .count(),
        0,
        "a pin mismatch must not be retried"
    );
    assert!(!directory.path().join("incoming").exists());
}

#[test]
fn a_fingerprint_cannot_be_fetched_for_non_ftps_destinations() {
    let destination = ResolvedDestination {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".into(),
        port: 21,
        username: "photographer".into(),
        remote_directory: String::new(),
        passive_mode: true,
        credential: Credential::Password("x".into()),
        pinned_certificate: None,
    };
    let failure = ftps_certificate_fingerprint(&destination, Duration::from_secs(10)).unwrap_err();
    assert!(failure.to_string().contains("FTPS"));
}

#[test]
fn a_self_signed_certificate_is_reported_as_not_trusted_and_not_retried() {
    let directory = tempfile::tempdir().unwrap();
    let certificate = generate_certificate();
    let address = spawn_ftps_server(directory.path(), &certificate);
    let source = upload_source_file(directory.path());

    let (collected, _job) = run_one_upload(&source, ftps_destination(address.port(), None));

    let failure = collected
        .iter()
        .find_map(|event| match event {
            UploadEvent::Failed {
                reason,
                trust_problem,
                ..
            } => Some((reason.clone(), *trust_problem)),
            _ => None,
        })
        .expect("a Failed event");
    assert_eq!(
        failure,
        (
            "the certificate of 127.0.0.1 is not trusted".to_owned(),
            Some(TrustProblem::CertificateNotTrusted)
        )
    );
    assert_eq!(
        collected
            .iter()
            .filter(|event| matches!(event, UploadEvent::Retrying { .. }))
            .count(),
        0
    );
}

#[test]
fn the_untrusted_servers_identity_names_its_fingerprint_subject_and_issuer() {
    let directory = tempfile::tempdir().unwrap();
    let certificate = generate_certificate();
    let address = spawn_ftps_server(directory.path(), &certificate);

    let identity = ftps_server_identity(
        &ftps_destination(address.port(), None),
        Duration::from_secs(10),
    )
    .unwrap();

    assert_eq!(identity.fingerprint, certificate.fingerprint);
    assert_eq!(identity.subject.as_deref(), Some("rcgen self signed cert"));
    assert_eq!(identity.issuer, identity.subject);
}

#[test]
fn trusting_the_shown_fingerprint_lets_the_connection_test_pass() {
    let directory = tempfile::tempdir().unwrap();
    let certificate = generate_certificate();
    let address = spawn_ftps_server(directory.path(), &certificate);
    let untrusted = ftps_destination(address.port(), None);
    let refusal = test_connection(&untrusted, Duration::from_secs(10)).unwrap_err();
    assert_eq!(
        refusal.trust_problem(),
        Some(TrustProblem::CertificateNotTrusted)
    );
    let shown = ftps_server_identity(&untrusted, Duration::from_secs(10)).unwrap();

    let pinned = ftps_destination(address.port(), Some(shown.fingerprint));

    assert!(test_connection(&pinned, Duration::from_secs(10)).is_ok());
}

#[test]
fn a_certificate_that_changed_after_pinning_is_reported_as_changed() {
    let directory = tempfile::tempdir().unwrap();
    let certificate = generate_certificate();
    let address = spawn_ftps_server(directory.path(), &certificate);
    let old_pin = generate_certificate().fingerprint;

    let refusal = test_connection(
        &ftps_destination(address.port(), Some(old_pin)),
        Duration::from_secs(10),
    )
    .unwrap_err();

    assert_eq!(
        refusal.trust_problem(),
        Some(TrustProblem::CertificateChanged)
    );
}

#[test]
fn a_server_presenting_the_pinned_certificate_without_its_key_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let genuine = generate_self_signed();
    let pinned_fingerprint = certificate_served_by(&genuine).fingerprint;
    let impostor = generate_impostor_presenting(&genuine);
    assert_eq!(impostor.fingerprint, pinned_fingerprint);
    let address = spawn_ftps_server(directory.path(), &impostor);
    let source = upload_source_file(directory.path());

    let (collected, _job) = run_one_upload(
        &source,
        ftps_destination(address.port(), Some(pinned_fingerprint)),
    );

    assert!(
        collected
            .iter()
            .any(|event| matches!(event, UploadEvent::Failed { .. })),
        "the impostor must not receive the upload: {collected:?}"
    );
    assert!(!directory.path().join("incoming").exists());
}

#[test]
fn a_server_presenting_a_certificate_without_its_key_cannot_have_its_identity_fetched() {
    let directory = tempfile::tempdir().unwrap();
    let impostor = generate_impostor_presenting(&generate_self_signed());
    let address = spawn_ftps_server(directory.path(), &impostor);

    let fetched = ftps_server_identity(
        &ftps_destination(address.port(), None),
        Duration::from_secs(10),
    );

    assert!(fetched.is_err(), "unexpectedly fetched {fetched:?}");
}
