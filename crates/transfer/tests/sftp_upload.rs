use std::collections::{HashMap, HashSet};
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::Duration;

use russh::keys::Algorithm;
use russh::server::{
    Auth, ChannelOpenHandle, Msg, PublicKeyOffer, Server as _, Session, VerifiedPublicKey,
};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, ExtendedReply, File, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle,
    SftpString, Status, StatusCode, Version,
};

#[cfg(unix)]
mod fake_agent;

use photorig_transfer::{
    Credential, IfExists, JobId, Protocol, QueueOptions, ResolvedDestination, TransferError,
    TrustProblem, TrustedHostKeys, UploadEvent, UploadJob, UploadQueue, known_hosts,
    test_connection_with_known_hosts,
};

#[derive(Default)]
struct TestState {
    root: PathBuf,
    expected_user: String,
    expected_password: String,
    accept_any_public_key: bool,
    drop_after_bytes: Option<u64>,
    bytes_written: AtomicU64,
    dropped: AtomicBool,
    silent_at: Option<SilentAt>,
    posix_rename: bool,
    refuse_remove: bool,
    write_delay: Duration,
    refuse_writes_saying: Option<&'static str>,
    free_blocks: Option<u64>,
    shares_no_cipher: bool,
    authorized_keys: Vec<russh::keys::ssh_key::PublicKey>,
    offered_keys: Mutex<Vec<(russh::keys::ssh_key::PublicKey, Algorithm)>>,
    keys_refused_before_the_server_hangs_up: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum SilentAt {
    Authentication,
    Subsystem,
    Open,
    Write,
    Close,
    Rename,
}

impl TestState {
    fn accepts(&self, offered: &russh::keys::ssh_key::PublicKey) -> bool {
        self.accept_any_public_key
            || (self.authorized_keys.iter()).any(|key| key.key_data() == offered.key_data())
    }

    async fn go_silent_at(&self, point: SilentAt) {
        if self.silent_at == Some(point) {
            std::future::pending::<()>().await;
        }
    }
}

fn password_state(root: &Path) -> TestState {
    TestState {
        root: root.to_path_buf(),
        expected_user: "photographer".into(),
        expected_password: "correct horse".into(),
        ..TestState::default()
    }
}

#[derive(Clone)]
struct TestSshServer {
    state: Arc<TestState>,
}

impl russh::server::Server for TestSshServer {
    type Handler = TestSshSession;

    fn new_client(&mut self, _peer_addr: Option<std::net::SocketAddr>) -> Self::Handler {
        TestSshSession {
            state: self.state.clone(),
            channels: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }
}

struct TestSshSession {
    state: Arc<TestState>,
    channels: Arc<tokio::sync::Mutex<HashMap<ChannelId, Channel<Msg>>>>,
}

impl russh::server::Handler for TestSshSession {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.state.go_silent_at(SilentAt::Authentication).await;
        if user == self.state.expected_user && password == self.state.expected_password {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey_offered(
        &mut self,
        _user: &str,
        offer: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        let offered = (offer.public_key.clone(), offer.algorithm.clone());
        self.state.offered_keys.lock().unwrap().push(offered);
        if self.state.accepts(offer.public_key) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey(
        &mut self,
        _user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if self.state.accepts(key.public_key) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.lock().await.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.state.silent_at == Some(SilentAt::Subsystem) {
            return Ok(());
        }
        if name != "sftp" {
            session.channel_failure(channel_id)?;
            return Ok(());
        }
        let channel = self
            .channels
            .lock()
            .await
            .remove(&channel_id)
            .expect("the channel was opened first");
        session.channel_success(channel_id)?;
        let handler = TestSftpHandler {
            state: self.state.clone(),
            handles: HashMap::new(),
            next_handle_id: 0,
            session: session.handle(),
        };
        russh_sftp::server::run(channel.into_stream(), handler).await;
        Ok(())
    }
}

struct TestSftpHandler {
    state: Arc<TestState>,
    handles: HashMap<SftpHandle, PathBuf>,
    next_handle_id: u64,
    session: russh::server::Handle,
}

impl TestSftpHandler {
    fn local_path(&self, remote_path: &str) -> PathBuf {
        self.state.root.join(remote_path.trim_start_matches('/'))
    }

    fn status_ok(id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".into(),
            language_tag: "en-US".into(),
        }
    }
}

impl russh_sftp::server::Handler for TestSftpHandler {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        Self::Error::OpUnsupported
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        self.state.go_silent_at(SilentAt::Open).await;
        let path = self.local_path(&filename);
        if pflags.contains(OpenFlags::READ) && !path.exists() {
            return Err(StatusCode::NoSuchFile);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| StatusCode::Failure)?;
        }
        self.next_handle_id += 1;
        let handle = SftpHandle::from(format!("handle-{}", self.next_handle_id));
        self.handles.insert(handle.clone(), path);
        Ok(Handle { id, handle })
    }

    async fn close(&mut self, id: u32, _handle: SftpHandle) -> Result<Status, Self::Error> {
        self.state.go_silent_at(SilentAt::Close).await;
        Ok(Self::status_ok(id))
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        self.state.go_silent_at(SilentAt::Write).await;
        tokio::time::sleep(self.state.write_delay).await;
        if let Some(words) = self.state.refuse_writes_saying {
            return Ok(Status {
                id,
                status_code: StatusCode::Failure,
                error_message: words.into(),
                language_tag: "en-US".into(),
            });
        }
        let path = match self.handles.get(&handle) {
            Some(path) => path.clone(),
            None => return Err(StatusCode::Failure),
        };
        if let Some(drop_after_bytes) = self.state.drop_after_bytes {
            let total = self
                .state
                .bytes_written
                .fetch_add(data.len() as u64, Ordering::SeqCst)
                + data.len() as u64;
            if total >= drop_after_bytes && !self.state.dropped.swap(true, Ordering::SeqCst) {
                let hang_up =
                    self.session
                        .disconnect(russh::Disconnect::ByApplication, "".into(), "".into());
                let _ = hang_up.await;
                std::future::pending::<()>().await;
            }
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|_| StatusCode::Failure)?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|_| StatusCode::Failure)?;
        file.write_all(&data).map_err(|_| StatusCode::Failure)?;
        Ok(Self::status_ok(id))
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let target = self.local_path(&path);
        let metadata = std::fs::metadata(&target).map_err(|_| StatusCode::NoSuchFile)?;
        let mut attrs = FileAttributes::dummy();
        attrs.size = Some(metadata.len());
        if metadata.is_dir() {
            attrs.set_dir(true);
        } else {
            attrs.set_regular(true);
        }
        Ok(Attrs { id, attrs })
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        std::fs::create_dir(self.local_path(&path)).map_err(|_| StatusCode::Failure)?;
        Ok(Self::status_ok(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: SftpString,
        newpath: SftpString,
    ) -> Result<Status, Self::Error> {
        self.state.go_silent_at(SilentAt::Rename).await;
        let target = self.local_path(&newpath);
        if target.exists() {
            return Err(StatusCode::Failure);
        }
        std::fs::rename(self.local_path(&oldpath), target).map_err(|_| StatusCode::Failure)?;
        Ok(Self::status_ok(id))
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        if self.state.refuse_remove {
            return Err(StatusCode::PermissionDenied);
        }
        std::fs::remove_file(self.local_path(&filename)).map_err(|_| StatusCode::NoSuchFile)?;
        Ok(Self::status_ok(id))
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        let mut version = Version::new();
        if self.state.posix_rename {
            version
                .extensions
                .insert("posix-rename@openssh.com".into(), "1".into());
        }
        if self.state.free_blocks.is_some() {
            version
                .extensions
                .insert("statvfs@openssh.com".into(), "2".into());
        }
        Ok(version)
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, Self::Error> {
        if request == "statvfs@openssh.com"
            && let Some(free_blocks) = self.state.free_blocks
        {
            return Ok(statvfs_reply(id, free_blocks));
        }
        if request != "posix-rename@openssh.com" || !self.state.posix_rename {
            return Err(StatusCode::OpUnsupported);
        }
        let (from, rest) = leading_ssh_string(&data);
        let (to, _) = leading_ssh_string(rest);
        std::fs::rename(self.local_path(from), self.local_path(to))
            .map_err(|_| StatusCode::Failure)?;
        Ok(Self::status_ok(id).into())
    }

    async fn realpath(&mut self, id: u32, _path: SftpString) -> Result<Name, Self::Error> {
        Ok(Name {
            id,
            files: vec![File::dummy("/")],
        })
    }
}

// An SSH string is a big-endian `u32` length followed by that many bytes (RFC 4251 section 5).
fn statvfs_reply(id: u32, free_blocks: u64) -> Packet {
    let (block_size, blocks) = (4096, 1 << 20);
    // bsize, frsize, blocks, bfree, bavail, then six fields about inodes, the id and the flags.
    let fields = [
        block_size,
        block_size,
        blocks,
        free_blocks,
        free_blocks,
        0,
        0,
        0,
        0,
        0,
        255,
    ];
    let data = fields
        .iter()
        .flat_map(|field: &u64| field.to_be_bytes())
        .collect();
    Packet::ExtendedReply(ExtendedReply { id, data })
}

fn leading_ssh_string(data: &[u8]) -> (&str, &[u8]) {
    let (length, rest) = data.split_at(4);
    let length = u32::from_be_bytes(length.try_into().unwrap()) as usize;
    let (text, rest) = rest.split_at(length);
    (std::str::from_utf8(text).unwrap(), rest)
}

static SERVER_HOST_KEYS: LazyLock<Mutex<HashMap<u16, russh::keys::ssh_key::PublicKey>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn store_trusting_server(port: u16, directory: &Path) -> PathBuf {
    let store = directory.join("known_hosts");
    let host_key = SERVER_HOST_KEYS
        .lock()
        .unwrap()
        .get(&port)
        .cloned()
        .expect("the test server registered its host key");
    remember(&store, port, &host_key, None);
    store
}

fn trusted_in(store: &Path) -> TrustedHostKeys {
    let store = store.to_path_buf();
    TrustedHostKeys::read_with(move || Ok(std::fs::read_to_string(&store).unwrap_or_default()))
}

fn remember(
    store: &Path,
    port: u16,
    key: &russh::keys::ssh_key::PublicKey,
    replaced: Option<&str>,
) {
    let stored = std::fs::read_to_string(store).unwrap_or_default();
    let key = key.to_openssh().unwrap();
    let line = known_hosts::line_to_remember(&stored, "127.0.0.1", port, &key, replaced)
        .unwrap()
        .expect("a key that is not stored yet");
    let mut lines: Vec<&str> = stored
        .lines()
        .filter(|line| !known_hosts::line_names_host(line, "127.0.0.1", port))
        .collect();
    lines.push(&line);
    std::fs::write(store, lines.join("\n")).unwrap();
}

fn remembered_in(store: &Path, port: u16) -> Vec<russh::keys::ssh_key::PublicKey> {
    let stored = std::fs::read_to_string(store).unwrap_or_default();
    known_hosts::remembered_keys(&stored, "127.0.0.1", port).unwrap()
}

fn spawn_test_sftp_server(state: Arc<TestState>) -> u16 {
    let preferred = match state.shares_no_cipher {
        true => russh::Preferred {
            cipher: std::borrow::Cow::Borrowed(&[russh::cipher::NONE]),
            ..russh::Preferred::default()
        },
        false => russh::Preferred::default(),
    };
    let max_auth_attempts = state.keys_refused_before_the_server_hangs_up.unwrap_or(10);
    let mut server = TestSshServer { state };
    let (port_sender, port_receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().expect("starting the test SSH runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("binding the test SSH listener");
            let port = listener
                .local_addr()
                .expect("reading the test SSH listener address")
                .port();
            let host_key = russh::keys::PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
                .expect("generating a host key");
            SERVER_HOST_KEYS
                .lock()
                .unwrap()
                .insert(port, host_key.public_key().clone());
            let _ = port_sender.send(port);
            let config = russh::server::Config {
                auth_rejection_time: Duration::from_secs(1),
                auth_rejection_time_initial: Some(Duration::ZERO),
                keys: vec![host_key],
                preferred,
                max_auth_attempts,
                ..Default::default()
            };
            server
                .run_on_socket(Arc::new(config), &listener)
                .await
                .expect("running the test SSH server");
        });
    });
    port_receiver
        .recv()
        .expect("the test SSH server reports its port")
}

fn quick_options(known_hosts: &Path) -> QueueOptions {
    QueueOptions {
        parallel_uploads_per_destination: 2,
        max_attempts: 4,
        first_retry_delay: Duration::from_millis(50),
        connect_timeout: Duration::from_secs(5),
        idle_timeout: Duration::from_secs(5),
        completion_timeout: Duration::from_secs(10),
        trusted_host_keys: Some(trusted_in(known_hosts)),
    }
}

fn sftp_destination(
    port: u16,
    remote_directory: &str,
    credential: Credential,
) -> ResolvedDestination {
    ResolvedDestination {
        protocol: Protocol::Sftp,
        host: "127.0.0.1".into(),
        port,
        username: "photographer".into(),
        remote_directory: remote_directory.into(),
        passive_mode: true,
        credential,
        pinned_certificate: None,
    }
}

fn password_credential() -> Credential {
    Credential::Password("correct horse".into())
}

fn upload_job(source: &Path, destination: ResolvedDestination) -> UploadJob {
    UploadJob {
        local_path: source.to_path_buf(),
        destination,
        remote_file_name: None,
        if_exists: IfExists::default(),
    }
}

fn collect_events_until_settled(
    events: &mpsc::Receiver<UploadEvent>,
    total_jobs: usize,
) -> Vec<UploadEvent> {
    let mut settled: HashSet<JobId> = HashSet::new();
    let mut collected = Vec::new();
    while settled.len() < total_jobs {
        let event = events
            .recv_timeout(Duration::from_secs(60))
            .expect("an upload event arrives");
        if let Some(job) = terminal_job_of(&event) {
            settled.insert(job);
        }
        collected.push(event);
    }
    collected
}

fn terminal_job_of(event: &UploadEvent) -> Option<JobId> {
    match event {
        UploadEvent::Succeeded { job, .. }
        | UploadEvent::Skipped { job, .. }
        | UploadEvent::Failed { job, .. }
        | UploadEvent::Canceled { job, .. } => Some(*job),
        _ => None,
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

fn assert_failed_with(events: &[UploadEvent], expected: JobId, reason_part: &str) {
    let failure = events
        .iter()
        .find(|event| matches!(event, UploadEvent::Failed { job, .. } if *job == expected));
    let UploadEvent::Failed { reason, .. } = failure.expect("a Failed event") else {
        unreachable!("the find matched a Failed event")
    };
    assert!(
        reason.contains(reason_part),
        "expected the failure reason to contain {reason_part:?}, got {reason:?}"
    );
}

fn count_retrying_events(events: &[UploadEvent]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, UploadEvent::Retrying { .. }))
        .count()
}

fn upload_source_file(directory: &Path) -> PathBuf {
    let samples_directory = std::env::var_os("PHOTORIG_SAMPLES")
        .map(PathBuf::from)
        .unwrap_or_default();
    if let Ok(entries) = std::fs::read_dir(&samples_directory) {
        for entry in entries.flatten() {
            let is_nef = entry
                .path()
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("nef"));
            if is_nef {
                let target = directory.join(entry.file_name());
                std::fs::copy(entry.path(), &target).expect("copying a sample NEF");
                return target;
            }
        }
    }
    write_generated_file(directory, "_DSC0001.NEF", 2 * 1024 * 1024)
}

fn write_generated_file(directory: &Path, name: &str, size: usize) -> PathBuf {
    let target = directory.join(name);
    let mut bytes = Vec::with_capacity(size);
    let mut value = 0xA5u8;
    for _ in 0..size {
        bytes.push(value);
        value = value.wrapping_mul(31).wrapping_add(17);
    }
    std::fs::write(&target, bytes).expect("writing a generated file");
    target
}

fn assert_no_part_files_in(directory: &Path) {
    let leftovers: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".part"))
        .collect();
    assert!(leftovers.is_empty(), "leftover part files: {leftovers:?}");
}

#[test]
fn uploads_a_file_through_a_part_name_then_a_rename() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());
    let source_bytes = std::fs::read(&source).unwrap();

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        quick_options(&store_trusting_server(port, temp.path())),
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "/incoming", password_credential()),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let uploaded = temp
        .path()
        .join("incoming")
        .join(source.file_name().unwrap());
    assert_eq!(std::fs::read(&uploaded).unwrap(), source_bytes);
    assert_no_part_files_in(&temp.path().join("incoming"));
}

#[test]
fn reports_login_refused_for_a_wrong_password() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        quick_options(&store_trusting_server(port, temp.path())),
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "/incoming", Credential::Password("wrong".into())),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_failed_with(&collected, job, "login refused");
    assert_eq!(count_retrying_events(&collected), 0);
}

#[test]
fn creates_missing_nested_remote_directories() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        quick_options(&store_trusting_server(port, temp.path())),
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "/incoming/2026-12-01", password_credential()),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let uploaded = temp
        .path()
        .join("incoming")
        .join("2026-12-01")
        .join(source.file_name().unwrap());
    assert!(uploaded.is_file(), "the uploaded file should exist");
}

#[test]
fn an_empty_remote_directory_uploads_into_the_login_directory() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let local_folder = temp.path().join("local");
    std::fs::create_dir(&local_folder).unwrap();
    let source = upload_source_file(&local_folder);

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        quick_options(&store_trusting_server(port, temp.path())),
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "", password_credential()),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    assert!(temp.path().join(source.file_name().unwrap()).is_file());
}

#[test]
fn resumes_a_dropped_connection_mid_file() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(TestState {
        drop_after_bytes: Some(64 * 1024),
        ..password_state(temp.path())
    });
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());
    let source_bytes = std::fs::read(&source).unwrap();
    assert!(source_bytes.len() as u64 > 128 * 1024);

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        quick_options(&store_trusting_server(port, temp.path())),
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "/incoming", password_credential()),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    assert_eq!(count_retrying_events(&collected), 1);
    let uploaded = temp
        .path()
        .join("incoming")
        .join(source.file_name().unwrap());
    assert_eq!(std::fs::read(&uploaded).unwrap(), source_bytes);
}

#[test]
fn a_refused_write_is_a_full_disk_when_the_server_says_so_or_has_no_room() {
    let rejected = "the server rejected the request: Failure";
    let cases = [
        ("No space left on device", None, "the remote disk is full"),
        // OpenSSH's sftp-server says only "Failure".
        ("Failure", Some(0), "the remote disk is full"),
        ("Failure", Some(1 << 18), rejected),
        ("Failure", None, rejected),
    ];
    for (words, free_blocks, reason) in cases {
        let temp = tempfile::tempdir().unwrap();
        let port = spawn_test_sftp_server(Arc::new(TestState {
            refuse_writes_saying: Some(words),
            free_blocks,
            ..password_state(temp.path())
        }));
        let store = store_trusting_server(port, temp.path());
        let source = upload_source_file(temp.path());

        let (events, job) = run_one_upload(port, &source, &store);

        assert_failed_with(&events, job, reason);
        assert_eq!(count_retrying_events(&events), 0, "{words} {free_blocks:?}");
    }
}

#[test]
fn a_server_with_no_algorithm_in_common_fails_instead_of_being_waited_for() {
    let temp = tempfile::tempdir().unwrap();
    let port = spawn_test_sftp_server(Arc::new(TestState {
        shares_no_cipher: true,
        ..password_state(temp.path())
    }));
    let store = store_trusting_server(port, temp.path());
    let source = write_generated_file(temp.path(), "a.jpg", 16);

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options(&store));
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "", password_credential()),
    ));
    let setback = first_setback(&event_receiver);
    queue.cancel(job);
    queue.shutdown();

    assert!(
        matches!(&setback, UploadEvent::Failed { reason, .. } if reason.contains("No common")),
        "{setback:?}"
    );
}

#[test]
fn authenticates_with_a_private_key_file() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(TestState {
        accept_any_public_key: true,
        ..password_state(temp.path())
    });
    let port = spawn_test_sftp_server(state);
    let private_key = russh::keys::PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
        .expect("generating a client key");
    let key_text = private_key
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .expect("serializing the client key");
    let key_path = temp.path().join("id_ed25519");
    std::fs::write(&key_path, key_text.as_str()).expect("writing the client key");
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        quick_options(&store_trusting_server(port, temp.path())),
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(
            port,
            "/incoming",
            Credential::KeyFile {
                path: key_path,
                passphrase: photorig_transfer::KeyPassphrase::NotGiven,
            },
        ),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let uploaded = temp
        .path()
        .join("incoming")
        .join(source.file_name().unwrap());
    assert!(uploaded.is_file(), "the uploaded file should exist");
}

fn try_connect_with_store(
    destination: &ResolvedDestination,
    known_hosts_store: &Path,
) -> Result<(), TransferError> {
    test_connection_with_known_hosts(
        destination,
        Duration::from_secs(10),
        Some(&trusted_in(known_hosts_store)),
    )
}

fn test_connection_with_store(
    destination: &ResolvedDestination,
    known_hosts_store: &Path,
) -> TransferError {
    try_connect_with_store(destination, known_hosts_store).unwrap_err()
}

fn unrelated_host_key() -> russh::keys::ssh_key::PublicKey {
    russh::keys::PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
        .expect("generating a decoy host key")
        .public_key()
        .clone()
}

fn run_one_upload(port: u16, source: &Path, known_hosts_store: &Path) -> (Vec<UploadEvent>, JobId) {
    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options(known_hosts_store));
    let job = queue.enqueue(upload_job(
        source,
        sftp_destination(port, "/incoming", password_credential()),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();
    (collected, job)
}

#[test]
fn an_unknown_host_key_is_refused_without_retrying_and_nothing_is_remembered() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());
    let known_hosts_store = temp.path().join("known_hosts");

    let (collected, job) = run_one_upload(port, &source, &known_hosts_store);

    assert_failed_with(&collected, job, "host key of 127.0.0.1 is not trusted");
    assert_eq!(count_retrying_events(&collected), 0);
    assert!(remembered_in(&known_hosts_store, port).is_empty());
    assert!(!temp.path().join("incoming").exists());
}

#[test]
fn an_unknown_host_key_names_the_presented_fingerprint_and_is_a_trust_problem() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let known_hosts_store = temp.path().join("known_hosts");
    let destination = sftp_destination(port, "/incoming", password_credential());

    let refusal = test_connection_with_store(&destination, &known_hosts_store);

    let TransferError::HostKeyNotTrusted {
        presented_fingerprint,
        presented_key,
        ..
    } = &refusal
    else {
        panic!("expected an untrusted host key, got {refusal:?}");
    };
    assert_eq!(
        refusal.trust_problem(),
        Some(TrustProblem::HostKeyNotTrusted)
    );
    assert!(
        presented_fingerprint.starts_with("SHA256:"),
        "{presented_fingerprint}"
    );
    assert!(presented_key.starts_with("ssh-ed25519 "), "{presented_key}");
}

#[test]
fn the_same_upload_succeeds_after_the_presented_host_key_is_remembered() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());
    let known_hosts_store = temp.path().join("known_hosts");
    let destination = sftp_destination(port, "/incoming", password_credential());
    let refusal = test_connection_with_store(&destination, &known_hosts_store);
    let TransferError::HostKeyNotTrusted {
        presented_fingerprint,
        presented_key,
        ..
    } = refusal
    else {
        panic!("expected an untrusted host key, got {refusal:?}");
    };

    let presented = russh::keys::ssh_key::PublicKey::from_openssh(&presented_key).unwrap();
    remember(&known_hosts_store, port, &presented, None);
    let (collected, job) = run_one_upload(port, &source, &known_hosts_store);

    assert_succeeded(&collected, job);
    assert_eq!(
        trusted_in(&known_hosts_store)
            .fingerprint_for("127.0.0.1", port)
            .unwrap(),
        Some(presented_fingerprint)
    );
}

#[test]
fn a_later_connection_with_the_same_host_key_is_accepted() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());
    let second_source = write_generated_file(temp.path(), "_DSC0002.NEF", 64 * 1024);
    let known_hosts_store = store_trusting_server(port, temp.path());

    let (first_run, first_job) = run_one_upload(port, &source, &known_hosts_store);
    let (second_run, second_job) = run_one_upload(port, &second_source, &known_hosts_store);

    assert_succeeded(&first_run, first_job);
    assert_succeeded(&second_run, second_job);
    assert_eq!(remembered_in(&known_hosts_store, port).len(), 1);
}

#[test]
fn a_changed_host_key_fails_the_connection_without_retrying() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let source = upload_source_file(temp.path());
    let known_hosts_store = temp.path().join("known_hosts");
    remember(&known_hosts_store, port, &unrelated_host_key(), None);

    let (collected, job) = run_one_upload(port, &source, &known_hosts_store);

    assert_failed_with(&collected, job, "host key for 127.0.0.1 changed");
    assert_eq!(count_retrying_events(&collected), 0);
    let remembered = remembered_in(&known_hosts_store, port);
    assert_eq!(remembered.len(), 1, "the changed key was not recorded");
}

#[test]
fn a_changed_host_key_names_the_presented_fingerprint_and_can_be_trusted_after_review() {
    let temp = tempfile::tempdir().unwrap();
    let state = Arc::new(password_state(temp.path()));
    let port = spawn_test_sftp_server(state);
    let known_hosts_store = temp.path().join("known_hosts");
    remember(&known_hosts_store, port, &unrelated_host_key(), None);
    let destination = sftp_destination(port, "/incoming", password_credential());
    let refusal = test_connection_with_store(&destination, &known_hosts_store);

    let TransferError::HostKeyChanged {
        remembered_fingerprint,
        presented_key,
        ..
    } = &refusal
    else {
        panic!("expected a changed host key, got {refusal:?}");
    };
    assert_eq!(refusal.trust_problem(), Some(TrustProblem::HostKeyChanged));
    let presented = russh::keys::ssh_key::PublicKey::from_openssh(presented_key).unwrap();
    remember(
        &known_hosts_store,
        port,
        &presented,
        Some(remembered_fingerprint),
    );

    assert!(try_connect_with_store(&destination, &known_hosts_store).is_ok());
}

#[test]
fn host_keys_that_cannot_be_read_refuse_the_connection_instead_of_offering_trust() {
    let temp = tempfile::tempdir().unwrap();
    let port = spawn_test_sftp_server(Arc::new(password_state(temp.path())));
    let destination = sftp_destination(port, "/incoming", password_credential());
    let unreadable = TrustedHostKeys::read_with(|| Err("the database is locked".to_owned()));

    let refusal =
        test_connection_with_known_hosts(&destination, Duration::from_secs(10), Some(&unreadable))
            .unwrap_err();

    assert!(
        matches!(refusal, TransferError::KnownHostsUnreadable { .. }),
        "{refusal:?}"
    );
    assert_eq!(refusal.trust_problem(), None);
}

fn send_named_with_policy(
    port: u16,
    known_hosts: &Path,
    source: &Path,
    remote_file_name: &str,
    if_exists: IfExists,
) -> (Vec<UploadEvent>, JobId) {
    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options(known_hosts));
    let job = queue.enqueue(UploadJob {
        remote_file_name: Some(remote_file_name.into()),
        if_exists,
        ..upload_job(
            source,
            sftp_destination(port, "/incoming", password_credential()),
        )
    });
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();
    (collected, job)
}

fn sftp_server_holding(root: &Path, existing: &[(&str, &[u8])]) -> u16 {
    std::fs::create_dir_all(root.join("incoming")).unwrap();
    for (name, bytes) in existing {
        std::fs::write(root.join("incoming").join(name), bytes).unwrap();
    }
    spawn_test_sftp_server(Arc::new(password_state(root)))
}

#[test]
fn replaces_a_file_the_server_already_has() {
    let temp = tempfile::tempdir().unwrap();
    let source = write_generated_file(temp.path(), "new.jpg", 4096);
    let port = sftp_server_holding(temp.path(), &[("photo.jpg", b"old")]);

    let (events, job) = send_named_with_policy(
        port,
        &store_trusting_server(port, temp.path()),
        &source,
        "photo.jpg",
        IfExists::Replace,
    );

    assert_succeeded(&events, job);
    assert_eq!(
        std::fs::read(temp.path().join("incoming/photo.jpg")).unwrap(),
        std::fs::read(&source).unwrap()
    );
}

#[test]
fn skips_a_file_the_server_already_has_without_sending_it() {
    let temp = tempfile::tempdir().unwrap();
    let source = write_generated_file(temp.path(), "new.jpg", 4096);
    let port = sftp_server_holding(temp.path(), &[("photo.jpg", b"old")]);

    let (events, job) = send_named_with_policy(
        port,
        &store_trusting_server(port, temp.path()),
        &source,
        "photo.jpg",
        IfExists::Skip,
    );

    assert!(events.iter().any(|event| matches!(
        event,
        UploadEvent::Skipped { job: skipped, .. } if *skipped == job
    )));
    assert_eq!(
        std::fs::read(temp.path().join("incoming/photo.jpg")).unwrap(),
        b"old"
    );
    assert_no_part_files_in(&temp.path().join("incoming"));
}

#[test]
fn renames_uniquely_around_files_the_server_already_has() {
    let temp = tempfile::tempdir().unwrap();
    let source = write_generated_file(temp.path(), "new.jpg", 4096);
    let port = sftp_server_holding(
        temp.path(),
        &[("photo.jpg", b"old"), ("photo_1.jpg", b"older")],
    );

    let (events, job) = send_named_with_policy(
        port,
        &store_trusting_server(port, temp.path()),
        &source,
        "photo.jpg",
        IfExists::RenameUniquely,
    );

    assert!(events.iter().any(|event| matches!(
        event,
        UploadEvent::Succeeded { job: sent, remote_file_name, .. }
            if *sent == job && remote_file_name == "photo_2.jpg"
    )));
    let incoming = temp.path().join("incoming");
    assert_eq!(
        std::fs::read(incoming.join("photo_2.jpg")).unwrap(),
        std::fs::read(&source).unwrap()
    );
    assert_eq!(std::fs::read(incoming.join("photo.jpg")).unwrap(), b"old");
    assert_eq!(
        std::fs::read(incoming.join("photo_1.jpg")).unwrap(),
        b"older"
    );
}

const SILENT_POINTS: [(SilentAt, usize, &str); 7] = [
    (SilentAt::Authentication, 16, "the authentication"),
    (SilentAt::Subsystem, 16, "the SFTP subsystem"),
    (SilentAt::Open, 16, "the upload to start"),
    // More than the writes the client sends ahead, so it has to wait for an acknowledgement.
    (SilentAt::Write, 2 * 1024 * 1024, "the upload to continue"),
    (SilentAt::Write, 16, "the upload to be confirmed"),
    (SilentAt::Close, 16, "the upload to be confirmed"),
    (SilentAt::Rename, 16, "the rename"),
];

// A failure before the login is waited out, so it arrives as the reason for waiting.
fn first_setback(events: &mpsc::Receiver<UploadEvent>) -> UploadEvent {
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(60))
            .expect("an upload event arrives");
        if matches!(
            event,
            UploadEvent::Failed { .. } | UploadEvent::Waiting { .. }
        ) {
            return event;
        }
    }
}

fn upload_to_silent_server(
    silent_at: SilentAt,
    length: usize,
    directory: &Path,
    options: impl FnOnce(&Path) -> QueueOptions,
) -> (UploadQueue, JobId, mpsc::Receiver<UploadEvent>) {
    let port = spawn_test_sftp_server(Arc::new(TestState {
        silent_at: Some(silent_at),
        ..password_state(directory)
    }));
    let source = write_generated_file(directory, "a.jpg", length);
    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(events, options(&store_trusting_server(port, directory)));
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "", password_credential()),
    ));
    (queue, job, event_receiver)
}

fn short_timeouts(known_hosts: &Path) -> QueueOptions {
    QueueOptions {
        max_attempts: 1,
        idle_timeout: Duration::from_secs(3),
        completion_timeout: Duration::from_secs(4),
        ..quick_options(known_hosts)
    }
}

#[test]
fn every_silent_point_times_out_naming_the_server_and_what_it_waited_for() {
    std::thread::scope(|scope| {
        for (silent_at, length, awaited) in SILENT_POINTS {
            scope.spawn(move || {
                let temp = tempfile::tempdir().unwrap();

                let (queue, job, event_receiver) =
                    upload_to_silent_server(silent_at, length, temp.path(), short_timeouts);
                let setback = first_setback(&event_receiver);
                queue.cancel(job);
                queue.shutdown();

                let expected = format!("timed out waiting for {awaited} from 127.0.0.1");
                let before_the_login = silent_at == SilentAt::Authentication;
                match setback {
                    UploadEvent::Waiting { reason, .. } if before_the_login => {
                        assert_eq!(reason, expected)
                    }
                    UploadEvent::Failed { reason, .. } if !before_the_login => {
                        assert!(reason.contains(&expected), "{silent_at:?}: {reason}")
                    }
                    other => panic!("{silent_at:?}: {other:?}"),
                }
            });
        }
    });
}

#[test]
fn cancel_takes_effect_at_every_silent_point() {
    for (silent_at, length, _) in SILENT_POINTS {
        let temp = tempfile::tempdir().unwrap();

        let (queue, job, event_receiver) =
            upload_to_silent_server(silent_at, length, temp.path(), patient_timeouts);
        std::thread::sleep(Duration::from_millis(500));
        queue.cancel(job);

        let settled =
            std::iter::from_fn(|| event_receiver.recv_timeout(Duration::from_secs(3)).ok())
                .find(|event| terminal_job_of(event) == Some(job));
        assert!(
            matches!(settled, Some(UploadEvent::Canceled { .. })),
            "{silent_at:?}: {settled:?}"
        );
        queue.shutdown();
    }
}

// Far beyond what the cancel tests wait, so only the cancel can end the upload in time.
fn patient_timeouts(known_hosts: &Path) -> QueueOptions {
    QueueOptions {
        idle_timeout: Duration::from_secs(60),
        completion_timeout: Duration::from_secs(60),
        ..quick_options(known_hosts)
    }
}

#[test]
fn a_server_that_never_says_hello_times_out() {
    let temp = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let source = write_generated_file(temp.path(), "a.jpg", 16);

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(events, short_timeouts(&temp.path().join("known_hosts")));
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "", password_credential()),
    ));
    let setback = first_setback(&event_receiver);
    queue.cancel(job);
    queue.shutdown();

    assert!(
        matches!(&setback, UploadEvent::Waiting { reason, .. }
            if reason == "timed out waiting for the SSH handshake from 127.0.0.1"),
        "{setback:?}"
    );
}

fn replace_a_delivered_file(state: impl FnOnce(&Path) -> TestState) {
    let temp = tempfile::tempdir().unwrap();
    let incoming = temp.path().join("incoming");
    std::fs::create_dir(&incoming).unwrap();
    std::fs::write(incoming.join("a.jpg"), b"delivered").unwrap();
    let port = spawn_test_sftp_server(Arc::new(state(temp.path())));
    let source = write_generated_file(temp.path(), "a.jpg", 16);

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        quick_options(&store_trusting_server(port, temp.path())),
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "/incoming", password_credential()),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let names: Vec<_> = std::fs::read_dir(&incoming)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["a.jpg"]);
    assert_eq!(
        std::fs::read(incoming.join("a.jpg")).unwrap(),
        std::fs::read(&source).unwrap()
    );
}

#[test]
fn replace_uses_the_posix_rename_extension_to_rename_over_the_old_file() {
    replace_a_delivered_file(|root| TestState {
        posix_rename: true,
        refuse_remove: true,
        ..password_state(root)
    });
}

#[test]
fn replace_swaps_the_files_without_the_posix_rename_extension() {
    replace_a_delivered_file(password_state);
}

#[test]
fn a_slow_upload_that_keeps_moving_is_not_cut() {
    let temp = tempfile::tempdir().unwrap();
    // Sixteen writes go out together and the last is acknowledged eleven seconds later, past
    // both the idle timeout and the ten seconds the SFTP library allows a request by default.
    let port = spawn_test_sftp_server(Arc::new(TestState {
        write_delay: Duration::from_millis(700),
        ..password_state(temp.path())
    }));
    let source = write_generated_file(temp.path(), "a.jpg", 512 * 1024);

    let (events, event_receiver) = mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        QueueOptions {
            max_attempts: 1,
            idle_timeout: Duration::from_secs(3),
            completion_timeout: Duration::from_secs(30),
            ..quick_options(&store_trusting_server(port, temp.path()))
        },
    );
    let job = queue.enqueue(upload_job(
        &source,
        sftp_destination(port, "", password_credential()),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
}

fn a_client_key(algorithm: Algorithm) -> russh::keys::PrivateKey {
    russh::keys::PrivateKey::random(&mut rand::rng(), algorithm).expect("generating a client key")
}

fn key_file_credential(folder: &Path, key: &russh::keys::PrivateKey) -> Credential {
    let text = key
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .expect("serializing the client key");
    let path = folder.join("id_client");
    std::fs::write(&path, text.as_str()).expect("writing the client key");
    Credential::KeyFile {
        path,
        passphrase: photorig_transfer::KeyPassphrase::NotGiven,
    }
}

fn sign_in_to(
    state: &Arc<TestState>,
    folder: &Path,
    credential: Credential,
    time_limit: Duration,
) -> Result<(), TransferError> {
    let port = spawn_test_sftp_server(state.clone());
    let destination = sftp_destination(port, "/incoming", credential);
    test_connection_with_known_hosts(
        &destination,
        time_limit,
        Some(&trusted_in(&store_trusting_server(port, folder))),
    )
}

#[test]
fn signs_with_an_rsa_key_using_sha2() {
    let temp = tempfile::tempdir().unwrap();
    let key = a_client_key(Algorithm::Rsa { hash: None });
    let state = Arc::new(TestState {
        authorized_keys: vec![key.public_key().clone()],
        ..password_state(temp.path())
    });
    let credential = key_file_credential(temp.path(), &key);

    sign_in_to(&state, temp.path(), credential, Duration::from_secs(10)).unwrap();

    let offered = state.offered_keys.lock().unwrap();
    assert!(
        matches!(offered[0].1, Algorithm::Rsa { hash: Some(_) }),
        "offered as {:?}",
        offered[0].1
    );
}

#[cfg(unix)]
mod agent_sign_in {
    use super::*;
    use crate::fake_agent::FakeAgent;

    const AMPLE_TIME: Duration = Duration::from_secs(10);

    fn keys(count: usize) -> Vec<russh::keys::PrivateKey> {
        (0..count)
            .map(|_| a_client_key(Algorithm::Ed25519))
            .collect()
    }

    fn public_data(key: &russh::keys::PrivateKey) -> russh::keys::ssh_key::public::KeyData {
        key.public_key().key_data().clone()
    }

    fn offered_keys(state: &TestState) -> Vec<russh::keys::ssh_key::public::KeyData> {
        (state.offered_keys.lock().unwrap().iter())
            .map(|(key, _)| key.key_data().clone())
            .collect()
    }

    fn server_knowing(folder: &Path, known: &[&russh::keys::PrivateKey]) -> TestState {
        TestState {
            authorized_keys: known.iter().map(|key| key.public_key().clone()).collect(),
            ..password_state(folder)
        }
    }

    fn sign_in_with(
        state: TestState,
        folder: &Path,
        agent: FakeAgent,
        time_limit: Duration,
    ) -> (Arc<TestState>, Result<(), TransferError>) {
        let state = Arc::new(state);
        let credential = Credential::Agent {
            socket: Some(agent.listen_in(folder)),
        };
        let outcome = sign_in_to(&state, folder, credential, time_limit);
        (state, outcome)
    }

    #[test]
    fn offers_the_agents_keys_in_its_order_until_one_is_accepted() {
        let temp = tempfile::tempdir().unwrap();
        let keys = keys(3);
        let state = server_knowing(temp.path(), &[&keys[1]]);
        let agent = FakeAgent {
            keys: keys.clone(),
            ..FakeAgent::default()
        };

        let (state, outcome) = sign_in_with(state, temp.path(), agent, AMPLE_TIME);

        outcome.unwrap();
        assert_eq!(
            offered_keys(&state),
            [public_data(&keys[0]), public_data(&keys[1])]
        );
    }

    #[test]
    fn says_that_the_server_accepted_none_of_the_keys() {
        let temp = tempfile::tempdir().unwrap();
        let state = server_knowing(temp.path(), &[]);
        let agent = FakeAgent {
            keys: keys(2),
            ..FakeAgent::default()
        };

        let (state, outcome) = sign_in_with(state, temp.path(), agent, AMPLE_TIME);

        assert!(
            matches!(outcome, Err(TransferError::AgentKeysRefused { .. })),
            "{outcome:?}"
        );
        assert_eq!(offered_keys(&state).len(), 2);
    }

    #[test]
    fn stops_when_the_server_hangs_up_after_a_few_keys() {
        let temp = tempfile::tempdir().unwrap();
        let keys = keys(5);
        let state = TestState {
            keys_refused_before_the_server_hangs_up: Some(2),
            ..server_knowing(temp.path(), &[&keys[4]])
        };
        let agent = FakeAgent {
            keys,
            ..FakeAgent::default()
        };

        let (state, outcome) = sign_in_with(state, temp.path(), agent, AMPLE_TIME);

        assert!(
            matches!(
                outcome,
                Err(TransferError::AgentKeysCutOff { tried: 3, .. })
            ),
            "{outcome:?}"
        );
        assert_eq!(offered_keys(&state).len(), 2);
    }

    #[test]
    fn goes_on_to_the_next_key_when_the_agent_will_not_sign_with_one() {
        let temp = tempfile::tempdir().unwrap();
        let keys = keys(2);
        let state = server_knowing(temp.path(), &[&keys[0], &keys[1]]);
        let agent = FakeAgent {
            keys,
            keys_it_will_not_sign_with: 1,
            ..FakeAgent::default()
        };

        let (_, outcome) = sign_in_with(state, temp.path(), agent, AMPLE_TIME);

        outcome.unwrap();
    }

    #[test]
    fn says_that_the_agent_did_not_sign() {
        let temp = tempfile::tempdir().unwrap();
        let keys = keys(1);
        let state = server_knowing(temp.path(), &[&keys[0]]);
        let agent = FakeAgent {
            keys,
            keys_it_will_not_sign_with: 1,
            ..FakeAgent::default()
        };

        let (_, outcome) = sign_in_with(state, temp.path(), agent, AMPLE_TIME);

        assert!(
            matches!(outcome, Err(TransferError::AgentDidNotSign)),
            "{outcome:?}"
        );
    }

    #[test]
    fn says_that_the_agent_has_no_keys() {
        let temp = tempfile::tempdir().unwrap();
        let state = server_knowing(temp.path(), &[]);

        let (_, outcome) = sign_in_with(state, temp.path(), FakeAgent::default(), AMPLE_TIME);

        assert!(
            matches!(outcome, Err(TransferError::AgentHasNoKeys)),
            "{outcome:?}"
        );
    }

    #[test]
    fn says_that_no_agent_is_running() {
        let temp = tempfile::tempdir().unwrap();
        let state = Arc::new(server_knowing(temp.path(), &[]));
        let credential = Credential::Agent {
            socket: Some(temp.path().join("nobody.socket")),
        };

        let outcome = sign_in_to(&state, temp.path(), credential, AMPLE_TIME);

        assert!(
            matches!(outcome, Err(TransferError::AgentNotRunning)),
            "{outcome:?}"
        );
    }

    #[test]
    fn does_not_wait_longer_than_the_time_limit_for_the_agent() {
        let time_limit = Duration::from_secs(2);
        let keys = keys(1);
        let silent = FakeAgent {
            never_answers: true,
            ..FakeAgent::default()
        };
        let never_signing = FakeAgent {
            keys: keys.clone(),
            never_signs: true,
            ..FakeAgent::default()
        };

        for agent in [silent, never_signing] {
            let temp = tempfile::tempdir().unwrap();
            let state = server_knowing(temp.path(), &[&keys[0]]);

            let (_, outcome) = sign_in_with(state, temp.path(), agent, time_limit);

            assert!(
                matches!(outcome, Err(TransferError::AgentSilent)),
                "{outcome:?}"
            );
        }
    }
}
