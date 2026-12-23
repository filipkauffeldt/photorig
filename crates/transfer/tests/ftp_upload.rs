use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use photorig_transfer::{
    Credential, IfExists, JobId, Protocol, QueueOptions, ResolvedDestination, SourceNow,
    UploadEvent, UploadJob, UploadQueue,
};

#[derive(Clone, Default)]
struct ServerBehavior {
    refuse_login: bool,
    reject_stor_with_full_disk: bool,
    drop_after_bytes: Option<u64>,
    drop_at_first_mkd: bool,
    hang_up_on_logins: usize,
    turn_away_connections: usize,
    drop_every_upload_after: Option<u64>,
    discard_dropped_uploads: bool,
    read_delay: Duration,
    wait_for_two_concurrent_uploads: bool,
    listen_on_ipv6: bool,
    refuse_data_connections: bool,
    silent_at: Option<SilentAt>,
    rename_overwrites: bool,
    refuse_renaming_part_files: bool,
    refuse_renaming_old_files: bool,
    refuse_delete: bool,
    lose_reply_to_rename: Option<usize>,
    delay_before_confirmation: Duration,
    delay_before_renaming_part_files: Duration,
    hold_at: Option<HoldAt>,
    control_idle_limit: Option<Duration>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum HoldAt {
    Login,
    Data,
    Confirmation,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum SilentAt {
    Greeting,
    Login,
    BeforeData,
    Data,
    AfterData,
    PartRename,
}

#[derive(Default)]
struct SharedState {
    commands: Mutex<Vec<String>>,
    bytes_written: AtomicU64,
    dropped: AtomicBool,
    concurrent_uploads: AtomicUsize,
    two_concurrent_uploads_reached: AtomicBool,
    concurrent_gate_consumed: AtomicBool,
    renames: AtomicUsize,
    logins: AtomicUsize,
    connections: AtomicUsize,
    holding: AtomicBool,
    released: AtomicBool,
}

impl SharedState {
    fn hold_until_released(&self) {
        self.holding.store(true, Ordering::SeqCst);
        wait_until_set(&self.released);
    }

    fn wait_until_holding(&self) {
        wait_until_set(&self.holding);
    }

    fn release(&self) {
        self.released.store(true, Ordering::SeqCst);
    }
}

fn wait_until_set(flag: &AtomicBool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !flag.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the other side never got there");
        std::thread::sleep(Duration::from_millis(10));
    }
}

enum DataOutcome {
    Complete,
    Dropped,
}

struct ScriptedFtpServer {
    root: PathBuf,
    behavior: ServerBehavior,
    shared: Arc<SharedState>,
}

impl ScriptedFtpServer {
    fn spawn(root: &Path, behavior: ServerBehavior) -> (SocketAddr, Arc<SharedState>) {
        let listener =
            TcpListener::bind(loopback_of(&behavior)).expect("binding the control listener");
        let address = listener
            .local_addr()
            .expect("reading the control listener address");
        let shared = Arc::new(SharedState::default());
        let root = root.to_path_buf();
        let server_shared = shared.clone();
        std::thread::spawn(move || {
            for control in listener.incoming() {
                let Ok(control) = control else { break };
                let server = ScriptedFtpServer {
                    root: root.clone(),
                    behavior: behavior.clone(),
                    shared: server_shared.clone(),
                };
                std::thread::spawn(move || server.handle_control_connection(control));
            }
        });
        (address, shared)
    }

    fn handle_control_connection(&self, control: TcpStream) {
        let mut control = control;
        control
            .set_read_timeout(Some(
                self.behavior
                    .control_idle_limit
                    .unwrap_or(Duration::from_secs(30)),
            ))
            .expect("setting the control read timeout");
        if self.behavior.silent_at == Some(SilentAt::Greeting) {
            stay_silent(&control);
            return;
        }
        if self.shared.connections.fetch_add(1, Ordering::SeqCst)
            < self.behavior.turn_away_connections
        {
            let _ = control.write_all(b"421 too many users, try again later\r\n");
            return;
        }
        let _ = control.write_all(b"220 scripted FTP server\r\n");
        let reader = BufReader::new(control.try_clone().expect("cloning the control stream"));
        let mut rest_offset: u64 = 0;
        let mut data_listener: Option<TcpListener> = None;
        let mut rename_source: Option<String> = None;
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if line.is_empty() {
                continue;
            }
            self.shared.commands.lock().unwrap().push(line.clone());
            let (command, argument) = match line.split_once(' ') {
                Some((command, argument)) => (command, argument),
                None => (line.as_str(), ""),
            };
            match command {
                "USER" => {
                    let _ = self.reply(&mut control, "331 password needed");
                }
                "PASS" if self.behavior.silent_at == Some(SilentAt::Login) => {
                    stay_silent(&control);
                    return;
                }
                "PASS"
                    if self.shared.logins.fetch_add(1, Ordering::SeqCst)
                        < self.behavior.hang_up_on_logins =>
                {
                    let _ = control.shutdown(Shutdown::Both);
                    return;
                }
                "PASS" => {
                    if self.behavior.hold_at == Some(HoldAt::Login) {
                        self.shared.hold_until_released();
                    }
                    if self.behavior.refuse_login {
                        let _ = self.reply(&mut control, "530 login refused");
                    } else {
                        let _ = self.reply(&mut control, "230 logged in");
                    }
                }
                "TYPE" => {
                    let _ = self.reply(&mut control, "200 type set");
                }
                "SYST" => {
                    let _ = self.reply(&mut control, "215 UNIX Type: L8");
                }
                "NOOP" => {
                    let _ = self.reply(&mut control, "200 ok");
                }
                "PWD" => {
                    let _ = self.reply(&mut control, "257 \"/\"");
                }
                "PASV" | "EPSV" if self.behavior.refuse_data_connections => {
                    let _ = self.reply(&mut control, "425 cannot open a data connection");
                }
                "PASV" if self.behavior.listen_on_ipv6 => {
                    let _ = self.reply(
                        &mut control,
                        "421 Could not listen for passive connection: invalid passive IP",
                    );
                }
                "PASV" => {
                    let listener =
                        TcpListener::bind("127.0.0.1:0").expect("binding the data listener");
                    let address = listener
                        .local_addr()
                        .expect("reading the data listener address");
                    data_listener = Some(listener);
                    let _ = self.reply(
                        &mut control,
                        &format!(
                            "227 Entering Passive Mode ({})",
                            passive_reply_tail(address)
                        ),
                    );
                }
                "EPSV" => {
                    let listener = TcpListener::bind(loopback_of(&self.behavior))
                        .expect("binding the data listener");
                    let address = listener
                        .local_addr()
                        .expect("reading the data listener address");
                    data_listener = Some(listener);
                    let _ = self.reply(
                        &mut control,
                        &format!(
                            "229 Entering Extended Passive Mode (|||{}|)",
                            address.port()
                        ),
                    );
                }
                "CWD" => {
                    if self.root.join(relative_path(argument)).is_dir() {
                        let _ = self.reply(&mut control, "250 directory changed");
                    } else {
                        let _ = self.reply(&mut control, "550 no such directory");
                    }
                }
                "MKD"
                    if self.behavior.drop_at_first_mkd
                        && !self.shared.dropped.swap(true, Ordering::SeqCst) =>
                {
                    let _ = control.shutdown(Shutdown::Both);
                    return;
                }
                "MKD" => match std::fs::create_dir(self.root.join(relative_path(argument))) {
                    Ok(()) => {
                        let _ = self.reply(&mut control, "257 directory created");
                    }
                    Err(_) => {
                        let _ = self.reply(&mut control, "550 cannot create the directory");
                    }
                },
                "SIZE" => match std::fs::metadata(self.root.join(relative_path(argument))) {
                    Ok(metadata) if metadata.is_file() => {
                        let _ = self.reply(&mut control, &format!("213 {}", metadata.len()));
                    }
                    _ => {
                        let _ = self.reply(&mut control, "550 no such file");
                    }
                },
                "REST" => {
                    rest_offset = argument.parse().unwrap_or(0);
                    let _ = self.reply(&mut control, &format!("350 restarting at {rest_offset}"));
                }
                "STOR" => {
                    if self.behavior.reject_stor_with_full_disk {
                        let _ = self.reply(&mut control, "552 exceeded storage allocation");
                        continue;
                    }
                    let listener = match data_listener.take() {
                        Some(listener) => listener,
                        None => {
                            let _ = self.reply(&mut control, "425 no data connection");
                            continue;
                        }
                    };
                    if self.behavior.silent_at == Some(SilentAt::BeforeData) {
                        stay_silent(&control);
                        return;
                    }
                    let _ = self.reply(&mut control, "150 opening data connection");
                    let data = match listener.accept() {
                        Ok((data, _)) => data,
                        Err(_) => {
                            let _ = self.reply(&mut control, "425 no data connection");
                            continue;
                        }
                    };
                    if self.behavior.silent_at == Some(SilentAt::Data) {
                        stay_silent(&control);
                        return;
                    }
                    if self.behavior.hold_at == Some(HoldAt::Data) {
                        self.shared.hold_until_released();
                    }
                    let outcome = self.receive_file_data(data, argument, rest_offset);
                    if matches!(outcome, DataOutcome::Dropped) {
                        let _ = control.shutdown(Shutdown::Both);
                        return;
                    }
                    if self.behavior.silent_at == Some(SilentAt::AfterData) {
                        stay_silent(&control);
                        return;
                    }
                    if self.behavior.hold_at == Some(HoldAt::Confirmation) {
                        self.shared.hold_until_released();
                    }
                    std::thread::sleep(self.behavior.delay_before_confirmation);
                    rest_offset = 0;
                    let _ = self.reply(&mut control, "226 transfer complete");
                }
                "LIST" => {
                    let Some(listener) = data_listener.take() else {
                        let _ = self.reply(&mut control, "425 no data connection");
                        continue;
                    };
                    let _ = self.reply(&mut control, "150 opening data connection");
                    match listener.accept() {
                        Ok((data, _)) => {
                            drop(data);
                            let _ = self.reply(&mut control, "226 transfer complete");
                        }
                        Err(_) => {
                            let _ = self.reply(&mut control, "425 no data connection");
                        }
                    }
                }
                "RNFR" => {
                    rename_source = Some(argument.into());
                    let _ = self.reply(&mut control, "350 ready for the destination");
                }
                "DELE" if self.behavior.refuse_delete => {
                    let _ = self.reply(&mut control, "550 cannot delete");
                }
                "DELE" => match std::fs::remove_file(self.root.join(relative_path(argument))) {
                    Ok(()) => {
                        let _ = self.reply(&mut control, "250 deleted");
                    }
                    Err(_) => {
                        let _ = self.reply(&mut control, "550 cannot delete");
                    }
                },
                "RNTO" => {
                    let from = rename_source.take().unwrap_or_default();
                    let from_path = self.root.join(relative_path(&from));
                    let to_path = self.root.join(relative_path(argument));
                    if (self.behavior.refuse_renaming_part_files && from.ends_with(".part"))
                        || (self.behavior.refuse_renaming_old_files && from.ends_with(".old"))
                    {
                        let _ = self.reply(&mut control, "550 cannot rename");
                        continue;
                    }
                    if to_path.exists() && !self.behavior.rename_overwrites {
                        let _ = self.reply(&mut control, "553 the target name exists");
                        continue;
                    }
                    if self.behavior.silent_at == Some(SilentAt::PartRename)
                        && from.ends_with(".part")
                    {
                        stay_silent(&control);
                        return;
                    }
                    if from.ends_with(".part") {
                        std::thread::sleep(self.behavior.delay_before_renaming_part_files);
                    }
                    match std::fs::rename(&from_path, &to_path) {
                        Ok(()) => {
                            let renames = self.shared.renames.fetch_add(1, Ordering::SeqCst) + 1;
                            if self.behavior.lose_reply_to_rename == Some(renames) {
                                let _ = control.shutdown(Shutdown::Both);
                                return;
                            }
                            let _ = self.reply(&mut control, "250 renamed");
                        }
                        Err(_) => {
                            let _ = self.reply(&mut control, "550 cannot rename");
                        }
                    }
                }
                "QUIT" => {
                    let _ = self.reply(&mut control, "221 bye");
                    break;
                }
                _ => {
                    let _ = self.reply(&mut control, "502 command not implemented");
                }
            }
        }
    }

    fn receive_file_data(
        &self,
        mut data: TcpStream,
        remote_path: &str,
        offset: u64,
    ) -> DataOutcome {
        let in_flight = self
            .shared
            .concurrent_uploads
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        if in_flight >= 2 {
            self.shared
                .two_concurrent_uploads_reached
                .store(true, Ordering::SeqCst);
        }
        if self.behavior.wait_for_two_concurrent_uploads
            && !self
                .shared
                .concurrent_gate_consumed
                .swap(true, Ordering::SeqCst)
        {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline
                && !self
                    .shared
                    .two_concurrent_uploads_reached
                    .load(Ordering::SeqCst)
            {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let outcome = self.write_received_bytes(&mut data, remote_path, offset);
        self.shared
            .concurrent_uploads
            .fetch_sub(1, Ordering::SeqCst);
        if matches!(outcome, DataOutcome::Dropped) {
            let _ = data.shutdown(Shutdown::Both);
        }
        outcome
    }

    fn write_received_bytes(
        &self,
        data: &mut TcpStream,
        remote_path: &str,
        offset: u64,
    ) -> DataOutcome {
        let target = self.root.join(relative_path(remote_path));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("creating the upload directory");
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .open(&target)
            .expect("opening the uploaded file");
        if offset > 0 {
            file.seek(SeekFrom::Start(offset))
                .expect("seeking to the resume offset");
        }
        let mut buffer = [0u8; 8192];
        let mut received = 0;
        loop {
            std::thread::sleep(self.behavior.read_delay);
            match data.read(&mut buffer) {
                Ok(0) => return DataOutcome::Complete,
                Ok(read_bytes) => {
                    file.write_all(&buffer[..read_bytes])
                        .expect("writing received upload bytes");
                    let total = self
                        .shared
                        .bytes_written
                        .fetch_add(read_bytes as u64, Ordering::SeqCst)
                        + read_bytes as u64;
                    if let Some(drop_after_bytes) = self.behavior.drop_after_bytes
                        && total >= drop_after_bytes
                        && !self.shared.dropped.swap(true, Ordering::SeqCst)
                    {
                        return DataOutcome::Dropped;
                    }
                    received += read_bytes as u64;
                    if self
                        .behavior
                        .drop_every_upload_after
                        .is_some_and(|limit| received >= limit)
                    {
                        if self.behavior.discard_dropped_uploads {
                            std::fs::remove_file(&target).expect("discarding the upload");
                        }
                        return DataOutcome::Dropped;
                    }
                }
                Err(_) => return DataOutcome::Complete,
            }
        }
    }

    fn reply(&self, control: &mut TcpStream, text: &str) -> std::io::Result<()> {
        control.write_all(text.as_bytes())?;
        control.write_all(b"\r\n")
    }
}

fn stay_silent(mut control: &TcpStream) {
    let mut ignored = [0u8; 512];
    while matches!(control.read(&mut ignored), Ok(read_bytes) if read_bytes > 0) {}
}

fn loopback_of(behavior: &ServerBehavior) -> &'static str {
    match behavior.listen_on_ipv6 {
        true => "[::1]:0",
        false => "127.0.0.1:0",
    }
}

fn passive_reply_tail(address: SocketAddr) -> String {
    let octets = match address.ip() {
        std::net::IpAddr::V4(ip) => ip.octets(),
        std::net::IpAddr::V6(_) => [127, 0, 0, 1],
    };
    let port = address.port();
    format!(
        "{},{},{},{},{},{}",
        octets[0],
        octets[1],
        octets[2],
        octets[3],
        port / 256,
        port % 256
    )
}

fn relative_path(remote_path: &str) -> PathBuf {
    PathBuf::from(remote_path.trim_start_matches('/'))
}

fn quick_options() -> QueueOptions {
    QueueOptions {
        parallel_uploads_per_destination: 2,
        max_attempts: 4,
        first_retry_delay: Duration::from_millis(50),
        connect_timeout: Duration::from_secs(5),
        idle_timeout: Duration::from_secs(5),
        completion_timeout: Duration::from_secs(10),
        trusted_host_keys: None,
    }
}

fn ftp_destination(address: SocketAddr, remote_directory: &str) -> ResolvedDestination {
    ResolvedDestination {
        protocol: Protocol::Ftp,
        host: address.ip().to_string(),
        port: address.port(),
        username: "photographer".into(),
        remote_directory: remote_directory.into(),
        passive_mode: true,
        credential: Credential::Password("correct horse".into()),
        pinned_certificate: None,
    }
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
    events: &std::sync::mpsc::Receiver<UploadEvent>,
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

fn count_events_matching(
    events: &[UploadEvent],
    predicate: impl Fn(&UploadEvent) -> bool,
) -> usize {
    events.iter().filter(|event| predicate(event)).count()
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
    write_generated_file_from_seed(directory, name, size, 0x5A)
}

fn write_generated_file_from_seed(directory: &Path, name: &str, size: usize, seed: u8) -> PathBuf {
    let target = directory.join(name);
    let mut bytes = Vec::with_capacity(size);
    let mut value = seed;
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
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    let source = upload_source_file(temp.path());
    let source_bytes = std::fs::read(&source).unwrap();

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let uploaded = server_root
        .join("incoming")
        .join(source.file_name().unwrap());
    assert_eq!(std::fs::read(&uploaded).unwrap(), source_bytes);
    let commands = shared.commands.lock().unwrap();
    let stor = commands
        .iter()
        .find(|command| command.starts_with("STOR /incoming/") && command.ends_with(".part"));
    assert!(
        stor.is_some(),
        "expected an STOR of a .part file in {commands:?}"
    );
    let rename = commands
        .iter()
        .find(|command| command.starts_with("RNTO /incoming/") && !command.ends_with(".part"));
    assert!(
        rename.is_some(),
        "expected an RNTO to the final name in {commands:?}"
    );
    drop(commands);
    assert_no_part_files_in(&server_root.join("incoming"));
}

#[test]
fn uploads_over_ipv6_where_the_server_only_offers_extended_passive_mode() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        listen_on_ipv6: true,
        ..ServerBehavior::default()
    };
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let source = upload_source_file(temp.path());
    let source_bytes = std::fs::read(&source).unwrap();

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let uploaded = server_root.join(source.file_name().unwrap());
    assert_eq!(std::fs::read(&uploaded).unwrap(), source_bytes);
    let commands = shared.commands.lock().unwrap();
    assert!(
        commands.iter().any(|command| command == "EPSV"),
        "expected EPSV in {commands:?}"
    );
}

#[test]
fn resumes_a_dropped_connection_mid_file() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        drop_after_bytes: Some(64 * 1024),
        ..ServerBehavior::default()
    };
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let source = upload_source_file(temp.path());
    let source_bytes = std::fs::read(&source).unwrap();
    assert!(source_bytes.len() as u64 > 128 * 1024);

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let retried = count_events_matching(&collected, |event| {
        matches!(event, UploadEvent::Retrying { .. })
    });
    assert_eq!(
        retried, 1,
        "expected exactly one Retrying event in {collected:?}"
    );
    let commands = shared.commands.lock().unwrap();
    assert!(
        commands.iter().any(|command| command.starts_with("REST ")),
        "expected an FTP REST command to resume in {commands:?}"
    );
    let uploaded = server_root
        .join("incoming")
        .join(source.file_name().unwrap());
    assert_eq!(std::fs::read(&uploaded).unwrap(), source_bytes);
}

#[test]
fn a_connection_lost_while_creating_the_remote_directory_is_retried() {
    let temp = tempfile::tempdir().unwrap();
    let behavior = ServerBehavior {
        drop_at_first_mkd: true,
        ..ServerBehavior::default()
    };
    let (address, _shared) = ScriptedFtpServer::spawn(temp.path(), behavior);
    let source = source_of_length(temp.path(), 5);

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
}

#[test]
fn a_server_that_cannot_be_reached_is_waited_for_however_long_it_takes() {
    let hanging_up = ServerBehavior {
        hang_up_on_logins: 6,
        ..ServerBehavior::default()
    };
    let full = ServerBehavior {
        turn_away_connections: 6,
        ..ServerBehavior::default()
    };
    let cases = [
        (hanging_up, "the connection to 127.0.0.1 dropped"),
        (full, "421 too many users, try again later"),
    ];
    for (behavior, expected_reason) in cases {
        let temp = tempfile::tempdir().unwrap();
        let (address, _shared) = ScriptedFtpServer::spawn(temp.path(), behavior);
        let source = source_of_length(temp.path(), 5);
        let (events, event_receiver) = std::sync::mpsc::channel();
        let options = QueueOptions {
            first_retry_delay: Duration::from_millis(5),
            ..quick_options()
        };
        let queue = UploadQueue::start_with(events, options);

        let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));

        let collected = collect_events_until_settled(&event_receiver, 1);
        queue.shutdown();
        assert_succeeded(&collected, job);
        let reasons: Vec<&str> = collected
            .iter()
            .filter_map(|event| match event {
                UploadEvent::Waiting { reason, .. } => Some(reason.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(reasons, [expected_reason; 6]);
    }
}

#[test]
fn drops_count_only_while_the_server_gets_no_further_into_the_file() {
    const KEPT_PER_ATTEMPT: u64 = 64 * 1024;
    for server_discards_dropped_uploads in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let server_root = temp.path().join("remote");
        std::fs::create_dir(&server_root).unwrap();
        let behavior = ServerBehavior {
            drop_every_upload_after: Some(KEPT_PER_ATTEMPT),
            discard_dropped_uploads: server_discards_dropped_uploads,
            ..ServerBehavior::default()
        };
        let (address, shared) = ScriptedFtpServer::spawn(&server_root, behavior);
        let source = source_of_length(temp.path(), KEPT_PER_ATTEMPT * 9 / 2);

        let (events, event_receiver) = std::sync::mpsc::channel();
        let options = QueueOptions {
            max_attempts: 2,
            ..quick_options()
        };
        let queue = UploadQueue::start_with(events, options);
        let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
        let collected = collect_events_until_settled(&event_receiver, 1);
        queue.shutdown();

        let commands = shared.commands.lock().unwrap();
        let uploads_started = commands
            .iter()
            .filter(|command| command.starts_with("STOR"))
            .count();
        if server_discards_dropped_uploads {
            assert_failed_with(&collected, job, "the connection to 127.0.0.1 dropped");
            assert_eq!(uploads_started, 2);
        } else {
            assert_succeeded(&collected, job);
            assert_eq!(uploads_started, 5);
        }
    }
}

#[test]
fn a_waiting_job_tries_at_once_on_retry_and_ends_at_once_on_cancel() {
    let temp = tempfile::tempdir().unwrap();
    let (queue, job, events) = waiting_job(temp.path());

    queue.retry(job);
    let tried_again = next_event(&events);
    queue.cancel(job);

    assert!(
        matches!(&tried_again, UploadEvent::Waiting { reason, .. }
            if reason == "host unreachable: 127.0.0.1"),
        "{tried_again:?}"
    );
    assert!(matches!(next_event(&events), UploadEvent::Canceled { .. }));
    queue.shutdown();
}

// The server stops the worker before the first byte, during the file and after the last one.
#[test]
fn a_job_is_withdrawn_only_while_nothing_of_it_is_going_out_or_has_arrived() {
    for (hold_at, can_be_withdrawn) in [
        (HoldAt::Login, true),
        (HoldAt::Data, false),
        (HoldAt::Confirmation, false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let server_root = temp.path().join("remote");
        std::fs::create_dir(&server_root).unwrap();
        let behavior = ServerBehavior {
            hold_at: Some(hold_at),
            ..ServerBehavior::default()
        };
        let (address, server) = ScriptedFtpServer::spawn(&server_root, behavior);
        let source =
            write_generated_file(temp.path(), "a.jpg", LARGER_THAN_SOCKET_BUFFERS as usize);
        let (events, event_receiver) = std::sync::mpsc::channel();
        let queue = UploadQueue::start_with(events, quick_options());
        let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
        server.wait_until_holding();

        let withdrawn = queue.withdraw_if_nothing_has_arrived(job);
        server.release();

        assert_eq!(withdrawn, can_be_withdrawn, "{hold_at:?}");
        let events = collect_events_until_settled(&event_receiver, 1);
        match can_be_withdrawn {
            true => {
                assert!(matches!(events.last(), Some(UploadEvent::Canceled { .. })));
                assert!(!server_root.join("incoming/a.jpg").exists());
            }
            false => {
                assert_succeeded(&events, job);
                assert!(!queue.withdraw_if_nothing_has_arrived(job), "{hold_at:?}");
            }
        }
        queue.shutdown();
    }
}

#[test]
fn a_job_waiting_for_its_server_is_withdrawn() {
    let temp = tempfile::tempdir().unwrap();
    let (queue, job, events) = waiting_job(temp.path());

    let withdrawn = queue.withdraw_if_nothing_has_arrived(job);

    assert!(withdrawn);
    assert!(matches!(next_event(&events), UploadEvent::Canceled { .. }));
    queue.shutdown();
}

#[test]
fn a_job_that_waits_to_resume_a_part_file_is_withdrawn() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        drop_after_bytes: Some(1024),
        ..ServerBehavior::default()
    };
    let (address, _server) = ScriptedFtpServer::spawn(&server_root, behavior);
    let source = write_generated_file(temp.path(), "a.jpg", LARGER_THAN_SOCKET_BUFFERS as usize);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        first_retry_delay: Duration::from_secs(30),
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    while !matches!(next_event(&event_receiver), UploadEvent::Retrying { .. }) {}

    let withdrawn = queue.withdraw_if_nothing_has_arrived(job);

    assert!(withdrawn);
    while !matches!(next_event(&event_receiver), UploadEvent::Canceled { .. }) {}
    assert!(!server_root.join("incoming/a.jpg").exists());
    queue.shutdown();
}

#[test]
fn a_job_still_waiting_for_its_turn_is_withdrawn_and_never_starts() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        hold_at: Some(HoldAt::Login),
        ..ServerBehavior::default()
    };
    let (address, server) = ScriptedFtpServer::spawn(&server_root, behavior);
    let first = write_generated_file(temp.path(), "a.jpg", 9);
    let second = write_generated_file(temp.path(), "b.jpg", 9);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        parallel_uploads_per_destination: 1,
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    let destination = ftp_destination(address, "/incoming");
    queue.enqueue(upload_job(&first, destination.clone()));
    let waiting = queue.enqueue(upload_job(&second, destination));
    server.wait_until_holding();

    let withdrawn = queue.withdraw_if_nothing_has_arrived(waiting);
    server.release();

    assert!(withdrawn);
    let events = collect_events_until_settled(&event_receiver, 2);
    let started_the_withdrawn = events
        .iter()
        .any(|event| matches!(event, UploadEvent::Started { job, .. } if *job == waiting));
    assert!(!started_the_withdrawn);
    assert!(!server_root.join("incoming/b.jpg").exists());
    queue.shutdown();
}

fn address_nobody_listens_on() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

fn next_event(events: &std::sync::mpsc::Receiver<UploadEvent>) -> UploadEvent {
    events
        .recv_timeout(Duration::from_secs(10))
        .expect("an event well before the next attempt is due")
}

// The next attempt is far off, so only what a test does can end the wait.
fn waiting_job(temp: &Path) -> (UploadQueue, JobId, std::sync::mpsc::Receiver<UploadEvent>) {
    let source = source_of_length(temp, 5);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        first_retry_delay: Duration::from_secs(30),
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    let destination = ftp_destination(address_nobody_listens_on(), "/incoming");
    let job = queue.enqueue(upload_job(&source, destination));
    assert!(matches!(
        next_event(&event_receiver),
        UploadEvent::Queued { .. }
    ));
    assert!(matches!(
        next_event(&event_receiver),
        UploadEvent::Started { .. }
    ));
    assert!(matches!(
        next_event(&event_receiver),
        UploadEvent::Waiting { .. }
    ));
    (queue, job, event_receiver)
}

#[test]
fn a_job_handed_in_while_its_worker_waits_takes_over_without_a_word_from_the_old_one() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    // Another attempt by the old worker would get through and send the older file.
    let behavior = ServerBehavior {
        hang_up_on_logins: 1,
        ..ServerBehavior::default()
    };
    let (address, _) = ScriptedFtpServer::spawn(&server_root, behavior);
    let destination = ftp_destination(address, "/incoming");
    let older = source_of_length(temp.path(), 5);
    let newer = write_generated_file(temp.path(), "newer.jpg", 9);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        first_retry_delay: Duration::from_secs(30),
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    let job = queue.enqueue(upload_job(&older, destination.clone()));
    while !matches!(next_event(&event_receiver), UploadEvent::Waiting { .. }) {}
    let events = event_receiver;

    queue.enqueue_with_id(job, upload_job(&newer, destination));

    let collected = collect_events_until_settled(&events, 1);
    queue.shutdown();
    assert!(
        matches!(collected[0], UploadEvent::Queued { .. }),
        "{collected:?}"
    );
    assert_succeeded(&collected, job);
    assert!(!server_root.join("incoming/a.jpg").exists());
    assert_eq!(
        std::fs::read(server_root.join("incoming/newer.jpg")).unwrap(),
        std::fs::read(&newer).unwrap()
    );
}

#[test]
fn a_job_handed_in_while_the_file_is_going_out_follows_it_and_cancel_ends_both() {
    for canceled in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let server_root = temp.path().join("remote");
        std::fs::create_dir(&server_root).unwrap();
        let behavior = ServerBehavior {
            hold_at: Some(HoldAt::Data),
            ..ServerBehavior::default()
        };
        let (address, server) = ScriptedFtpServer::spawn(&server_root, behavior);
        let size = LARGER_THAN_SOCKET_BUFFERS as usize;
        let older = write_generated_file(temp.path(), "a.jpg", size);
        let newer = write_generated_file(temp.path(), "newer.jpg", 9);
        let destination = ftp_destination(address, "/incoming");
        let (events, event_receiver) = std::sync::mpsc::channel();
        let queue = UploadQueue::start_with(events, quick_options());
        let job = queue.enqueue(upload_job(&older, destination.clone()));
        server.wait_until_holding();

        queue.enqueue_with_id(job, upload_job(&newer, destination));
        if canceled {
            queue.cancel(job);
        }
        server.release();

        let first = collect_events_until_settled(&event_receiver, 1);
        if canceled {
            assert!(matches!(first.last(), Some(UploadEvent::Canceled { .. })));
            queue.shutdown();
            assert!(event_receiver.try_recv().is_err());
        } else {
            assert_succeeded(&first, job);
            assert_succeeded(&collect_events_until_settled(&event_receiver, 1), job);
            queue.shutdown();
            assert!(server_root.join("incoming/newer.jpg").is_file());
        }
    }
}

#[test]
fn a_retry_of_a_job_that_is_canceled_but_still_running_is_kept() {
    let temp = tempfile::tempdir().unwrap();
    let (queue, job, events) = waiting_job(temp.path());

    queue.cancel(job);
    queue.retry(job);

    assert!(matches!(next_event(&events), UploadEvent::Canceled { .. }));
    assert!(matches!(next_event(&events), UploadEvent::Queued { .. }));
    assert!(matches!(next_event(&events), UploadEvent::Started { .. }));
    queue.shutdown();
}

#[test]
fn a_waiting_job_handed_back_as_failed_stops_waiting() {
    let temp = tempfile::tempdir().unwrap();
    let (queue, job, events) = waiting_job(temp.path());
    let destination = ftp_destination(address_nobody_listens_on(), "/incoming");

    queue.restore_failed(job, upload_job(&temp.path().join("a.jpg"), destination));
    queue.retry(job);

    // It is not queued again before the worker that was waiting has ended.
    while !matches!(next_event(&events), UploadEvent::Queued { .. }) {}
    queue.shutdown();
}

#[test]
fn reports_login_refused_for_a_wrong_password() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        refuse_login: true,
        ..ServerBehavior::default()
    };
    let (address, _shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_failed_with(&collected, job, "login refused");
    let retried = count_events_matching(&collected, |event| {
        matches!(event, UploadEvent::Retrying { .. })
    });
    assert_eq!(retried, 0, "a refused login must not be retried");
}

#[test]
fn reports_a_full_remote_disk_clearly() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        reject_stor_with_full_disk: true,
        ..ServerBehavior::default()
    };
    let (address, _shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_failed_with(&collected, job, "disk is full");
    let retried = count_events_matching(&collected, |event| {
        matches!(event, UploadEvent::Retrying { .. })
    });
    assert_eq!(retried, 0, "a full disk must not be retried");
}

#[test]
fn a_relative_remote_directory_is_created_under_the_login_directory_and_the_session_returns_there()
{
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(
        &source,
        ftp_destination(address, "incoming/2026"),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let uploaded = server_root
        .join("incoming")
        .join("2026")
        .join(source.file_name().unwrap());
    assert!(uploaded.exists());
    let commands = shared.commands.lock().unwrap();
    let made: Vec<&String> = commands
        .iter()
        .filter(|command| command.starts_with("MKD"))
        .collect();
    assert_eq!(
        made,
        ["MKD /incoming", "MKD /incoming/2026"],
        "{commands:?}"
    );
    let stor = commands
        .iter()
        .position(|command| command.starts_with("STOR"))
        .expect("an STOR");
    let back_home = commands[..stor]
        .iter()
        .rposition(|command| command.starts_with("CWD"))
        .map(|at| commands[at].as_str());
    assert_eq!(back_home, Some("CWD /"), "{commands:?}");
}

#[test]
fn creates_missing_nested_remote_directories() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(
        &source,
        ftp_destination(address, "/incoming/2026-12-01"),
    ));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    let commands = shared.commands.lock().unwrap();
    assert!(
        commands.iter().any(|command| command == "MKD /incoming"),
        "expected MKD /incoming in {commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|command| command == "MKD /incoming/2026-12-01"),
        "expected MKD /incoming/2026-12-01 in {commands:?}"
    );
    let uploaded = server_root
        .join("incoming")
        .join("2026-12-01")
        .join(source.file_name().unwrap());
    assert!(uploaded.is_file(), "the uploaded file should exist");
}

#[test]
fn runs_two_uploads_in_parallel_per_destination() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        wait_for_two_concurrent_uploads: true,
        ..ServerBehavior::default()
    };
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let first = write_generated_file(temp.path(), "first.NEF", 256 * 1024);
    let second = write_generated_file(temp.path(), "second.NEF", 256 * 1024);

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let destination = ftp_destination(address, "/incoming");
    let first_job = queue.enqueue(upload_job(&first, destination.clone()));
    let second_job = queue.enqueue(upload_job(&second, destination));
    let collected = collect_events_until_settled(&event_receiver, 2);
    queue.shutdown();

    assert_succeeded(&collected, first_job);
    assert_succeeded(&collected, second_job);
    assert!(
        shared.two_concurrent_uploads_reached.load(Ordering::SeqCst),
        "two uploads should have been in flight at once"
    );
}

#[test]
fn a_parallel_limit_of_one_serializes_uploads_to_a_destination() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        wait_for_two_concurrent_uploads: true,
        ..ServerBehavior::default()
    };
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let first = write_generated_file(temp.path(), "first.NEF", 256 * 1024);
    let second = write_generated_file(temp.path(), "second.NEF", 256 * 1024);

    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        parallel_uploads_per_destination: 1,
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    let destination = ftp_destination(address, "/incoming");
    let first_job = queue.enqueue(upload_job(&first, destination.clone()));
    let second_job = queue.enqueue(upload_job(&second, destination));
    let collected = collect_events_until_settled(&event_receiver, 2);
    queue.shutdown();

    assert_succeeded(&collected, first_job);
    assert_succeeded(&collected, second_job);
    assert!(
        !shared.two_concurrent_uploads_reached.load(Ordering::SeqCst),
        "a parallel limit of one must keep uploads to a destination serial"
    );
}

#[test]
fn cancels_a_pending_job_before_it_starts() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        read_delay: Duration::from_millis(5),
        ..ServerBehavior::default()
    };
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let first = write_generated_file(temp.path(), "first.NEF", 512 * 1024);
    let second = write_generated_file(temp.path(), "second.NEF", 512 * 1024);

    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        parallel_uploads_per_destination: 1,
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    let destination = ftp_destination(address, "/incoming");
    let first_job = queue.enqueue(upload_job(&first, destination.clone()));
    let second_job = queue.enqueue(upload_job(&second, destination));
    queue.cancel(second_job);
    let collected = collect_events_until_settled(&event_receiver, 2);
    queue.shutdown();

    assert_succeeded(&collected, first_job);
    assert!(
        collected
            .iter()
            .any(|event| matches!(event, UploadEvent::Canceled { job, .. } if *job == second_job)),
        "expected a Canceled event in {collected:?}"
    );
    let commands = shared.commands.lock().unwrap();
    assert!(
        !commands
            .iter()
            .any(|command| command.contains("second.NEF")),
        "a canceled job must never reach the server: {commands:?}"
    );
}

#[test]
fn retrying_a_failed_job_runs_it_again() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        reject_stor_with_full_disk: true,
        ..ServerBehavior::default()
    };
    let (address, _shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let first_round = collect_events_until_settled(&event_receiver, 1);
    queue.retry(job);
    let second_round = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_failed_with(&first_round, job, "disk is full");
    assert_failed_with(&second_round, job, "disk is full");
    let queued_again = second_round
        .iter()
        .any(|event| matches!(event, UploadEvent::Queued { .. }));
    assert!(queued_again, "expected a fresh Queued event after retry");
}

#[test]
fn a_restored_failed_job_waits_until_it_is_retried() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.reserve_job_id();
    queue.restore_failed(
        job,
        upload_job(&source, ftp_destination(address, "/incoming")),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        shared.commands.lock().unwrap().is_empty(),
        "a restored failed job must not contact the server"
    );
    queue.retry(job);
    let events = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&events, job);
}

#[test]
fn a_job_enqueued_under_a_reserved_id_replaces_the_failed_one_with_that_id() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let (address, _shared) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    let source = upload_source_file(temp.path());
    let missing = temp.path().join("gone.jpg");

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.reserve_job_id();
    queue.restore_failed(
        job,
        upload_job(&missing, ftp_destination(address, "/incoming")),
    );
    queue.enqueue_with_id(
        job,
        upload_job(&source, ftp_destination(address, "/incoming")),
    );
    let events = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&events, job);
}

#[test]
fn an_empty_remote_directory_uploads_into_the_login_directory() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    let source = upload_source_file(temp.path());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    assert!(server_root.join(source.file_name().unwrap()).is_file());
    let commands = shared.commands.lock().unwrap();
    assert!(
        !commands
            .iter()
            .any(|command| command.starts_with("CWD") || command.starts_with("MKD")),
        "an empty directory should not change directory: {commands:?}"
    );
}

#[test]
fn testing_an_empty_remote_directory_succeeds() {
    let temp = tempfile::tempdir().unwrap();
    let (address, _) = ScriptedFtpServer::spawn(temp.path(), ServerBehavior::default());

    let result =
        photorig_transfer::test_connection(&ftp_destination(address, ""), Duration::from_secs(5));

    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn testing_a_connection_lists_over_a_data_channel_without_sending_a_file() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("incoming")).unwrap();
    let (address, shared) = ScriptedFtpServer::spawn(temp.path(), ServerBehavior::default());

    for remote_directory in ["", "/incoming", "/incoming/not-yet-there"] {
        let result = photorig_transfer::test_connection(
            &ftp_destination(address, remote_directory),
            Duration::from_secs(5),
        );

        assert!(result.is_ok(), "{remote_directory:?}: {result:?}");
    }

    let commands = shared.commands.lock().unwrap();
    let listings = commands
        .iter()
        .filter(|command| command.starts_with("LIST"))
        .count();
    assert_eq!(listings, 3, "{commands:?}");
    assert!(
        !commands.iter().any(|command| command.starts_with("STOR")),
        "{commands:?}"
    );
}

#[test]
fn testing_a_server_that_refuses_data_connections_fails_with_its_reason() {
    for listen_on_ipv6 in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let behavior = ServerBehavior {
            listen_on_ipv6,
            refuse_data_connections: true,
            ..ServerBehavior::default()
        };
        let (address, _) = ScriptedFtpServer::spawn(temp.path(), behavior);

        let failure = photorig_transfer::test_connection(
            &ftp_destination(address, ""),
            Duration::from_secs(5),
        )
        .unwrap_err();

        assert_eq!(
            failure.to_string(),
            "the server rejected the request: 425 cannot open a data connection",
            "IPv6: {listen_on_ipv6}"
        );
    }
}

fn spawn_ssh_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binding the SSH listener");
    let address = listener.local_addr().expect("reading the SSH address");
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            let Ok(mut connection) = connection else {
                break;
            };
            let _ = connection.write_all(b"SSH-2.0-OpenSSH_9.6\r\n");
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    address
}

#[test]
fn an_ftp_or_ftps_connection_to_an_ssh_port_says_to_choose_sftp() {
    let address = spawn_ssh_server();

    for protocol in [Protocol::Ftp, Protocol::Ftps] {
        let destination = ResolvedDestination {
            protocol,
            ..ftp_destination(address, "")
        };

        let failure =
            photorig_transfer::test_connection(&destination, Duration::from_secs(5)).unwrap_err();

        assert_eq!(
            failure.to_string(),
            format!("port {} speaks SSH: choose SFTP", address.port()),
            "{protocol:?}"
        );
    }
}

#[test]
fn a_server_that_greets_with_garbage_is_still_a_malformed_response() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            let Ok(mut connection) = connection else {
                break;
            };
            let _ = connection.write_all(b"hello there\r\n");
            std::thread::sleep(Duration::from_millis(200));
        }
    });

    let failure =
        photorig_transfer::test_connection(&ftp_destination(address, ""), Duration::from_secs(5))
            .unwrap_err();

    assert!(
        failure.to_string().contains("malformed response"),
        "{failure}"
    );
}

fn send_named_with_policy(
    address: SocketAddr,
    source: &Path,
    remote_file_name: &str,
    if_exists: IfExists,
) -> (Vec<UploadEvent>, JobId) {
    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(UploadJob {
        remote_file_name: Some(remote_file_name.into()),
        if_exists,
        ..upload_job(source, ftp_destination(address, "/incoming"))
    });
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();
    (collected, job)
}

fn server_holding_files(
    temp: &Path,
    existing: &[(&str, &[u8])],
) -> (PathBuf, SocketAddr, Arc<SharedState>) {
    let server_root = temp.join("remote");
    std::fs::create_dir_all(server_root.join("incoming")).unwrap();
    for (name, bytes) in existing {
        std::fs::write(server_root.join("incoming").join(name), bytes).unwrap();
    }
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    (server_root, address, shared)
}

#[test]
fn replaces_a_file_the_server_already_has() {
    let temp = tempfile::tempdir().unwrap();
    let source = write_generated_file(temp.path(), "new.jpg", 4096);
    let (server_root, address, _) = server_holding_files(temp.path(), &[("photo.jpg", b"old")]);

    let (events, job) = send_named_with_policy(address, &source, "photo.jpg", IfExists::Replace);

    assert_succeeded(&events, job);
    assert_eq!(
        std::fs::read(server_root.join("incoming/photo.jpg")).unwrap(),
        std::fs::read(&source).unwrap()
    );
}

#[test]
fn skips_a_file_the_server_already_has_without_sending_it() {
    let temp = tempfile::tempdir().unwrap();
    let source = write_generated_file(temp.path(), "new.jpg", 4096);
    let (server_root, address, shared) =
        server_holding_files(temp.path(), &[("photo.jpg", b"old")]);

    let (events, job) = send_named_with_policy(address, &source, "photo.jpg", IfExists::Skip);

    assert!(events.iter().any(|event| matches!(
        event,
        UploadEvent::Skipped { job: skipped, .. } if *skipped == job
    )));
    assert_eq!(
        std::fs::read(server_root.join("incoming/photo.jpg")).unwrap(),
        b"old"
    );
    let commands = shared.commands.lock().unwrap();
    assert!(!commands.iter().any(|command| command.starts_with("STOR")));
}

#[test]
fn renames_uniquely_around_files_the_server_already_has() {
    let temp = tempfile::tempdir().unwrap();
    let source = write_generated_file(temp.path(), "new.jpg", 4096);
    let (server_root, address, _) = server_holding_files(
        temp.path(),
        &[("photo.jpg", b"old"), ("photo_1.jpg", b"older")],
    );

    let (events, job) =
        send_named_with_policy(address, &source, "photo.jpg", IfExists::RenameUniquely);

    assert!(events.iter().any(|event| matches!(
        event,
        UploadEvent::Succeeded { job: sent, remote_file_name, .. }
            if *sent == job && remote_file_name == "photo_2.jpg"
    )));
    let incoming = server_root.join("incoming");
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

fn same_named_file_on_card(temp: &Path, card: &str, seed: u8) -> PathBuf {
    let card_directory = temp.join(card);
    std::fs::create_dir_all(&card_directory).unwrap();
    write_generated_file_from_seed(&card_directory, "DSC_0001.NEF", 512 * 1024, seed)
}

#[test]
fn does_not_resume_the_partial_upload_of_a_different_file_with_the_same_name() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        drop_after_bytes: Some(20 * 1024),
        ..ServerBehavior::default()
    };
    let (address, _) = ScriptedFtpServer::spawn(&server_root, behavior);
    let first_card_file = same_named_file_on_card(temp.path(), "card0", 0x11);
    let second_card_file = same_named_file_on_card(temp.path(), "card1", 0x77);
    // Long enough to cancel the first job before it resumes its own partial upload.
    let options = QueueOptions {
        first_retry_delay: Duration::from_secs(30),
        ..quick_options()
    };

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, options);
    let destination = ftp_destination(address, "/incoming");
    let interrupted_job = queue.enqueue(upload_job(&first_card_file, destination.clone()));
    while !matches!(
        event_receiver.recv_timeout(Duration::from_secs(60)),
        Ok(UploadEvent::Retrying { .. })
    ) {}
    queue.cancel(interrupted_job);
    collect_events_until_settled(&event_receiver, 1);
    let second_card_job = queue.enqueue(upload_job(&second_card_file, destination));
    let second_card = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&second_card, second_card_job);
    let uploaded = server_root.join("incoming/DSC_0001.NEF");
    assert!(
        std::fs::read(&uploaded).unwrap() == std::fs::read(&second_card_file).unwrap(),
        "the published file must hold the second card's bytes and nothing of the first card's"
    );
}

fn succeeded_remote_names(events: &[UploadEvent]) -> Vec<(JobId, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            UploadEvent::Succeeded {
                job,
                remote_file_name,
                ..
            } => Some((*job, remote_file_name.clone())),
            _ => None,
        })
        .collect()
}

fn two_same_named_jobs_at_once(
    temp: &Path,
    if_exists: IfExists,
) -> (PathBuf, [(JobId, PathBuf); 2], Vec<UploadEvent>) {
    let (server_root, address, _) = server_holding_files_slowly(
        temp,
        &[("DSC_0001.NEF", b"already there")],
        Duration::from_millis(5),
    );
    let first_card_file = same_named_file_on_card(temp, "card0", 0x11);
    let second_card_file = same_named_file_on_card(temp, "card1", 0x77);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let destination = ftp_destination(address, "/incoming");
    let enqueue = |source: &Path| {
        queue.enqueue(UploadJob {
            if_exists,
            ..upload_job(source, destination.clone())
        })
    };
    let second_card_job = enqueue(&second_card_file);
    let first_card_job = enqueue(&first_card_file);
    let collected = collect_events_until_settled(&event_receiver, 2);
    queue.shutdown();
    (
        server_root,
        [
            (first_card_job, first_card_file),
            (second_card_job, second_card_file),
        ],
        collected,
    )
}

fn server_holding_files_slowly(
    temp: &Path,
    existing: &[(&str, &[u8])],
    read_delay: Duration,
) -> (PathBuf, SocketAddr, Arc<SharedState>) {
    let server_root = temp.join("remote");
    std::fs::create_dir_all(server_root.join("incoming")).unwrap();
    for (name, bytes) in existing {
        std::fs::write(server_root.join("incoming").join(name), bytes).unwrap();
    }
    let behavior = ServerBehavior {
        read_delay,
        ..ServerBehavior::default()
    };
    let (address, shared) = ScriptedFtpServer::spawn(&server_root, behavior);
    (server_root, address, shared)
}

#[test]
fn two_simultaneous_unique_renames_of_the_same_name_get_different_names() {
    let temp = tempfile::tempdir().unwrap();

    let (server_root, jobs, collected) =
        two_same_named_jobs_at_once(temp.path(), IfExists::RenameUniquely);

    let names = succeeded_remote_names(&collected);
    assert_eq!(names.len(), 2, "both uploads should succeed: {collected:?}");
    for (job, source) in &jobs {
        let (_, remote_name) = names
            .iter()
            .find(|(succeeded, _)| succeeded == job)
            .expect("each job reports its remote name");
        assert!(
            std::fs::read(server_root.join("incoming").join(remote_name)).unwrap()
                == std::fs::read(source).unwrap(),
            "{remote_name} must hold the bytes of the file the job reported it for"
        );
    }
    assert_ne!(names[0].1, names[1].1);
}

#[test]
fn two_simultaneous_replacements_of_the_same_name_leave_one_whole_file() {
    let temp = tempfile::tempdir().unwrap();

    let (server_root, jobs, collected) =
        two_same_named_jobs_at_once(temp.path(), IfExists::Replace);

    assert_eq!(
        succeeded_remote_names(&collected).len(),
        2,
        "both uploads should succeed: {collected:?}"
    );
    let published = std::fs::read(server_root.join("incoming/DSC_0001.NEF")).unwrap();
    assert!(
        jobs.iter()
            .any(|(_, source)| std::fs::read(source).unwrap() == published),
        "the published file must be exactly one of the two sources"
    );
}

fn short_timeouts() -> QueueOptions {
    QueueOptions {
        max_attempts: 1,
        idle_timeout: Duration::from_secs(2),
        completion_timeout: Duration::from_secs(3),
        ..quick_options()
    }
}

// Bigger than the loopback buffers, so a server that stops reading stalls the writes themselves.
const LARGER_THAN_SOCKET_BUFFERS: u64 = 32 * 1024 * 1024;

const SILENT_POINTS: [(SilentAt, u64, &str); 6] = [
    (SilentAt::Greeting, 5, "the greeting"),
    (SilentAt::Login, 5, "the login"),
    (SilentAt::BeforeData, 5, "the upload to start"),
    (
        SilentAt::Data,
        LARGER_THAN_SOCKET_BUFFERS,
        "the upload to continue",
    ),
    (SilentAt::AfterData, 5, "the upload to be confirmed"),
    (SilentAt::PartRename, 5, "the rename"),
];

fn source_of_length(directory: &Path, length: u64) -> PathBuf {
    let source = directory.join("a.jpg");
    std::fs::File::create(&source)
        .and_then(|file| file.set_len(length))
        .expect("writing the source file");
    source
}

// A failure before the login is waited out, so it arrives as the reason for waiting.
fn first_setback(events: &std::sync::mpsc::Receiver<UploadEvent>) -> UploadEvent {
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

fn upload_to_silent_server(silent_at: SilentAt, length: u64) {
    let temp = tempfile::tempdir().unwrap();
    let source = source_of_length(temp.path(), length);
    let (address, _) = ScriptedFtpServer::spawn(
        temp.path(),
        ServerBehavior {
            silent_at: Some(silent_at),
            ..ServerBehavior::default()
        },
    );

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, short_timeouts());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let setback = first_setback(&event_receiver);
    queue.cancel(job);
    queue.shutdown();

    let awaited = SILENT_POINTS
        .iter()
        .find(|(point, ..)| *point == silent_at)
        .map(|(.., awaited)| awaited)
        .unwrap();
    let expected = format!("timed out waiting for {awaited} from 127.0.0.1");
    let before_the_login = matches!(silent_at, SilentAt::Greeting | SilentAt::Login);
    match setback {
        UploadEvent::Waiting { reason, .. } if before_the_login => assert_eq!(reason, expected),
        UploadEvent::Failed { reason, .. } if !before_the_login => {
            assert!(reason.contains(&expected), "{silent_at:?}: {reason}")
        }
        other => panic!("{silent_at:?}: {other:?}"),
    }
}

#[test]
fn every_silent_point_times_out_naming_the_server_and_what_it_waited_for() {
    std::thread::scope(|scope| {
        for (silent_at, length, _) in SILENT_POINTS {
            scope.spawn(move || upload_to_silent_server(silent_at, length));
        }
    });
}

#[test]
fn cancel_takes_effect_at_every_silent_point() {
    for (silent_at, length, _) in SILENT_POINTS {
        let temp = tempfile::tempdir().unwrap();
        let source = source_of_length(temp.path(), length);
        let (address, shared) = ScriptedFtpServer::spawn(
            temp.path(),
            ServerBehavior {
                silent_at: Some(silent_at),
                ..ServerBehavior::default()
            },
        );

        let (events, event_receiver) = std::sync::mpsc::channel();
        let queue = UploadQueue::start_with(events, patient_timeouts());
        let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
        wait_until_silent(&shared, silent_at);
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
fn patient_timeouts() -> QueueOptions {
    QueueOptions {
        idle_timeout: Duration::from_secs(60),
        completion_timeout: Duration::from_secs(60),
        ..quick_options()
    }
}

fn wait_until_silent(shared: &SharedState, silent_at: SilentAt) {
    let last_command = match silent_at {
        SilentAt::Greeting => None,
        SilentAt::Login => Some("PASS"),
        SilentAt::BeforeData | SilentAt::Data | SilentAt::AfterData => Some("STOR"),
        SilentAt::PartRename => Some("RNTO"),
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while let Some(last_command) = last_command
        && !shared
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with(last_command))
    {
        assert!(Instant::now() < deadline, "never reached {last_command}");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(300));
}

#[test]
fn a_timeout_is_retried() {
    let temp = tempfile::tempdir().unwrap();
    let source = source_of_length(temp.path(), 5);
    let (address, _) = ScriptedFtpServer::spawn(
        temp.path(),
        ServerBehavior {
            silent_at: Some(SilentAt::BeforeData),
            ..ServerBehavior::default()
        },
    );

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        QueueOptions {
            max_attempts: 2,
            ..short_timeouts()
        },
    );
    queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_eq!(
        count_events_matching(&collected, |event| matches!(
            event,
            UploadEvent::Retrying { .. }
        )),
        1
    );
}

#[test]
fn a_slow_upload_that_keeps_moving_outlasts_the_idle_timeout() {
    let temp = tempfile::tempdir().unwrap();
    let source = source_of_length(temp.path(), 8 * 1024 * 1024);
    let (address, _) = ScriptedFtpServer::spawn(
        temp.path(),
        ServerBehavior {
            read_delay: Duration::from_millis(5),
            ..ServerBehavior::default()
        },
    );
    let idle_timeout = Duration::from_secs(3);

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        QueueOptions {
            max_attempts: 1,
            idle_timeout,
            completion_timeout: Duration::from_secs(30),
            ..quick_options()
        },
    );
    let started = Instant::now();
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
    assert!(started.elapsed() > idle_timeout);
}

#[test]
fn a_late_confirmation_gets_the_longer_limit() {
    let temp = tempfile::tempdir().unwrap();
    let source = source_of_length(temp.path(), 5);
    let (address, _) = ScriptedFtpServer::spawn(
        temp.path(),
        ServerBehavior {
            delay_before_confirmation: Duration::from_secs(3),
            ..ServerBehavior::default()
        },
    );

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(
        events,
        QueueOptions {
            completion_timeout: Duration::from_secs(30),
            ..short_timeouts()
        },
    );
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_succeeded(&collected, job);
}

struct Replacement {
    collected: Vec<UploadEvent>,
    job: JobId,
    incoming: PathBuf,
    commands: Vec<String>,
    _temp: tempfile::TempDir,
}

impl Replacement {
    fn run(behavior: ServerBehavior, if_exists: IfExists) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let incoming = temp.path().join("incoming");
        std::fs::create_dir(&incoming).unwrap();
        if if_exists == IfExists::Replace {
            std::fs::write(incoming.join("a.jpg"), b"delivered").unwrap();
        }
        let source = temp.path().join("a.jpg");
        std::fs::write(&source, b"newer edit").unwrap();
        let (address, shared) = ScriptedFtpServer::spawn(temp.path(), behavior);

        let (events, event_receiver) = std::sync::mpsc::channel();
        let queue = UploadQueue::start_with(events, quick_options());
        let job = queue.enqueue(UploadJob {
            if_exists,
            ..upload_job(&source, ftp_destination(address, "/incoming"))
        });
        let collected = collect_events_until_settled(&event_receiver, 1);
        queue.shutdown();
        let commands = shared.commands.lock().unwrap().clone();

        Self {
            collected,
            job,
            incoming,
            commands,
            _temp: temp,
        }
    }

    fn files(&self) -> Vec<(String, String)> {
        let mut files: Vec<_> = std::fs::read_dir(&self.incoming)
            .unwrap()
            .flatten()
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read_to_string(entry.path()).unwrap(),
                )
            })
            .collect();
        files.sort();
        files
    }

    fn uploads(&self) -> usize {
        self.commands
            .iter()
            .filter(|command| command.starts_with("STOR"))
            .count()
    }
}

fn only_the_new_file() -> Vec<(String, String)> {
    vec![("a.jpg".into(), "newer edit".into())]
}

#[test]
fn replace_renames_over_the_old_file_where_the_server_allows_it() {
    let replacement = Replacement::run(
        ServerBehavior {
            rename_overwrites: true,
            ..ServerBehavior::default()
        },
        IfExists::Replace,
    );

    assert_succeeded(&replacement.collected, replacement.job);
    assert_eq!(replacement.files(), only_the_new_file());
    assert!(
        !replacement
            .commands
            .iter()
            .any(|command| command.starts_with("DELE") || command == "RNFR /incoming/a.jpg")
    );
}

#[test]
fn replace_swaps_the_files_where_the_server_refuses_to_rename_over_one() {
    let replacement = Replacement::run(ServerBehavior::default(), IfExists::Replace);

    assert_succeeded(&replacement.collected, replacement.job);
    assert_eq!(replacement.files(), only_the_new_file());
}

#[test]
fn a_refused_rename_leaves_the_delivered_file_in_place() {
    let replacement = Replacement::run(
        ServerBehavior {
            refuse_renaming_part_files: true,
            ..ServerBehavior::default()
        },
        IfExists::Replace,
    );

    assert_failed_with(&replacement.collected, replacement.job, "cannot rename");
    let files = replacement.files();
    assert_eq!(files[0], ("a.jpg".into(), "delivered".into()));
    assert!(files.iter().all(|(name, _)| !name.ends_with(".old")));
}

#[test]
fn a_file_that_cannot_be_put_back_is_named_in_the_failure() {
    let replacement = Replacement::run(
        ServerBehavior {
            refuse_renaming_part_files: true,
            refuse_renaming_old_files: true,
            ..ServerBehavior::default()
        },
        IfExists::Replace,
    );

    let (old_name, content) = replacement
        .files()
        .into_iter()
        .find(|(name, _)| name.ends_with(".old"))
        .expect("the old file is kept on the server");
    assert_eq!(content, "delivered");
    assert_failed_with(
        &replacement.collected,
        replacement.job,
        &format!("look for the old file at /incoming/{old_name}"),
    );
}

#[test]
fn an_old_file_that_cannot_be_removed_is_reported_beside_the_delivered_new_one() {
    let replacement = Replacement::run(
        ServerBehavior {
            refuse_delete: true,
            ..ServerBehavior::default()
        },
        IfExists::Replace,
    );

    assert_failed_with(
        &replacement.collected,
        replacement.job,
        "the new file is in place, but the old one is still at /incoming/a.jpg.",
    );
    assert_eq!(replacement.files()[0], only_the_new_file()[0]);
}

#[test]
fn a_retry_recovers_a_connection_lost_after_the_old_file_was_moved_aside() {
    let replacement = Replacement::run(
        ServerBehavior {
            lose_reply_to_rename: Some(1),
            ..ServerBehavior::default()
        },
        IfExists::Replace,
    );

    assert_succeeded(&replacement.collected, replacement.job);
    assert_eq!(replacement.files(), only_the_new_file());
}

#[test]
fn a_retry_recovers_a_connection_lost_before_the_old_file_was_removed() {
    let replacement = Replacement::run(
        ServerBehavior {
            lose_reply_to_rename: Some(2),
            ..ServerBehavior::default()
        },
        IfExists::Replace,
    );

    assert_succeeded(&replacement.collected, replacement.job);
    assert_eq!(replacement.files(), only_the_new_file());
    assert_eq!(replacement.uploads(), 1);
}

#[test]
fn a_rename_whose_reply_was_lost_is_not_uploaded_a_second_time() {
    for if_exists in [IfExists::Skip, IfExists::RenameUniquely] {
        let replacement = Replacement::run(
            ServerBehavior {
                lose_reply_to_rename: Some(1),
                ..ServerBehavior::default()
            },
            if_exists,
        );

        assert_succeeded(&replacement.collected, replacement.job);
        assert_eq!(replacement.files(), only_the_new_file(), "{if_exists:?}");
        assert_eq!(replacement.uploads(), 1);
    }
}

#[test]
fn a_worker_that_moved_an_old_file_aside_settles_it_before_the_next_job_starts() {
    let temp = tempfile::tempdir().unwrap();
    let incoming = temp.path().join("incoming");
    std::fs::create_dir(&incoming).unwrap();
    std::fs::write(incoming.join("a.jpg"), b"delivered").unwrap();
    let source = temp.path().join("a.jpg");
    std::fs::write(&source, b"newer edit").unwrap();
    let behavior = ServerBehavior {
        lose_reply_to_rename: Some(1),
        ..ServerBehavior::default()
    };
    let (address, _) = ScriptedFtpServer::spawn(temp.path(), behavior);
    let destination = ftp_destination(address, "/incoming");
    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        first_retry_delay: Duration::from_secs(30),
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    let job = queue.enqueue(upload_job(&source, destination.clone()));
    while !matches!(next_event(&event_receiver), UploadEvent::Retrying { .. }) {}

    std::fs::write(&source, b"the latest edit").unwrap();
    queue.enqueue_with_id(job, upload_job(&source, destination));

    assert_succeeded(&collect_events_until_settled(&event_receiver, 1), job);
    assert_succeeded(&collect_events_until_settled(&event_receiver, 1), job);
    queue.shutdown();
    assert!(!holds_an_old_file(&incoming));
}

fn holds_an_old_file(directory: &Path) -> bool {
    std::fs::read_dir(directory)
        .unwrap()
        .any(|file| file.unwrap().path().to_string_lossy().ends_with(".old"))
}

#[test]
fn contents_changed_between_two_attempts_go_out_whole_and_alone() {
    let cases = [
        // Dropped in the middle of the file.
        (Some(4), None),
        // The old file is aside and the new one not yet in its place.
        (None, Some(1)),
        // The first contents are in place, but the reply to that rename never came.
        (None, Some(2)),
    ];
    for (drop_after_bytes, lose_reply_to_rename) in cases {
        let temp = tempfile::tempdir().unwrap();
        let incoming = temp.path().join("incoming");
        std::fs::create_dir(&incoming).unwrap();
        std::fs::write(incoming.join("a.jpg"), b"delivered").unwrap();
        let source = temp.path().join("a.jpg");
        std::fs::write(&source, b"first caption").unwrap();
        let behavior = ServerBehavior {
            drop_after_bytes,
            lose_reply_to_rename,
            ..ServerBehavior::default()
        };
        let (address, _) = ScriptedFtpServer::spawn(temp.path(), behavior);
        let (events, event_receiver) = std::sync::mpsc::channel();
        let options = QueueOptions {
            first_retry_delay: Duration::from_secs(30),
            ..quick_options()
        };
        let queue = UploadQueue::start_with(events, options);
        let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
        while !matches!(next_event(&event_receiver), UploadEvent::Retrying { .. }) {}

        // As long as before, so that the size cannot tell the two apart.
        std::fs::write(&source, b"other caption").unwrap();
        queue.retry(job);

        assert_succeeded(&collect_events_until_settled(&event_receiver, 1), job);
        queue.shutdown();
        assert_eq!(
            std::fs::read(incoming.join("a.jpg")).unwrap(),
            b"other caption",
            "{drop_after_bytes:?} {lose_reply_to_rename:?}"
        );
        assert!(!holds_an_old_file(&incoming));
    }
}

#[test]
fn a_file_written_to_in_place_while_it_is_sent_goes_out_again() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("a.jpg");
    std::fs::write(&source, b"raw data").unwrap();
    let behavior = ServerBehavior {
        hold_at: Some(HoldAt::Confirmation),
        ..ServerBehavior::default()
    };
    let (address, server) = ScriptedFtpServer::spawn(temp.path(), behavior);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    server.wait_until_holding();

    std::fs::OpenOptions::new()
        .append(true)
        .open(&source)
        .and_then(|mut file| file.write_all(b", new pointer"))
        .unwrap();
    server.release();

    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();
    assert_succeeded(&collected, job);
    assert!(
        collected
            .iter()
            .all(|event| !matches!(event, UploadEvent::Retrying { .. }))
    );
    assert_eq!(
        std::fs::read(temp.path().join("incoming/a.jpg")).unwrap(),
        b"raw data, new pointer"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_file_is_not_held_open_between_attempts() {
    let temp = tempfile::tempdir().unwrap();
    let source = source_of_length(temp.path(), 64 * 1024);
    let behavior = ServerBehavior {
        drop_after_bytes: Some(1024),
        ..ServerBehavior::default()
    };
    let (address, _) = ScriptedFtpServer::spawn(temp.path(), behavior);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let options = QueueOptions {
        first_retry_delay: Duration::from_secs(30),
        ..quick_options()
    };
    let queue = UploadQueue::start_with(events, options);
    queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    while !matches!(next_event(&event_receiver), UploadEvent::Retrying { .. }) {}

    let held = std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|descriptor| std::fs::read_link(descriptor.ok()?.path()).ok())
        .any(|target| target == source.canonicalize().unwrap());

    assert!(!held);
    queue.shutdown();
}

#[test]
fn a_file_that_goes_missing_while_the_server_is_down_fails_at_once() {
    let temp = tempfile::tempdir().unwrap();
    let (queue, job, events) = waiting_job(temp.path());

    std::fs::remove_file(temp.path().join("a.jpg")).unwrap();
    queue.retry(job);

    let collected = [next_event(&events)];
    assert_failed_with(&collected, job, "cannot open the local file");
    queue.shutdown();
}

struct CanceledSwap {
    collected: Vec<UploadEvent>,
    job: JobId,
    final_path: PathBuf,
    _temp: tempfile::TempDir,
}

// Cancels once the old file is out of the way and the new one is being renamed into its place.
fn cancel_in_the_middle_of_a_swap(behavior: ServerBehavior) -> CanceledSwap {
    let temp = tempfile::tempdir().unwrap();
    let final_path = temp.path().join("incoming/a.jpg");
    std::fs::create_dir(temp.path().join("incoming")).unwrap();
    std::fs::write(&final_path, b"delivered").unwrap();
    let source = temp.path().join("a.jpg");
    std::fs::write(&source, b"newer edit").unwrap();
    let (address, shared) = ScriptedFtpServer::spawn(temp.path(), behavior);

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, patient_timeouts());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    let deadline = Instant::now() + Duration::from_secs(30);
    // The refused rename, moving the old file aside, then the new file into place.
    while shared
        .commands
        .lock()
        .unwrap()
        .iter()
        .filter(|command| command.starts_with("RNTO"))
        .count()
        < 3
    {
        assert!(Instant::now() < deadline, "the swap never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    queue.cancel(job);
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    CanceledSwap {
        collected,
        job,
        final_path,
        _temp: temp,
    }
}

#[test]
fn a_cancel_during_a_swap_lets_a_healthy_server_finish_it() {
    let swap = cancel_in_the_middle_of_a_swap(ServerBehavior {
        delay_before_renaming_part_files: Duration::from_millis(300),
        ..ServerBehavior::default()
    });

    assert_succeeded(&swap.collected, swap.job);
    assert_eq!(std::fs::read(&swap.final_path).unwrap(), b"newer edit");
}

#[test]
fn a_cancel_during_a_swap_the_server_never_finishes_says_where_the_old_file_is() {
    let swap = cancel_in_the_middle_of_a_swap(ServerBehavior {
        silent_at: Some(SilentAt::PartRename),
        ..ServerBehavior::default()
    });

    assert_failed_with(
        &swap.collected,
        swap.job,
        "the upload was canceled; look for the old file at /incoming/a.jpg.",
    );
}

#[test]
fn a_file_name_with_a_newline_is_refused_without_retrying() {
    let temp = tempfile::tempdir().unwrap();
    let source = source_of_length(temp.path(), 5);
    let (address, _) = ScriptedFtpServer::spawn(temp.path(), ServerBehavior::default());

    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(UploadJob {
        remote_file_name: Some("a\nb.jpg".into()),
        ..upload_job(&source, ftp_destination(address, "/incoming"))
    });
    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();

    assert_failed_with(
        &collected,
        job,
        r#""a\nb.jpg" contains a control character"#,
    );
    assert_eq!(
        count_events_matching(&collected, |event| matches!(
            event,
            UploadEvent::Retrying { .. }
        )),
        0
    );
}

#[test]
fn a_held_job_starts_once_released_and_reads_its_file_where_it_was_moved_to() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let (address, _) = ScriptedFtpServer::spawn(&server_root, ServerBehavior::default());
    let old_name = write_generated_file(temp.path(), "2.jpg", 5_000);
    let new_name = temp.path().join("1.jpg");
    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.reserve_job_id();

    queue.hold_source(job);
    queue.enqueue_with_id(
        job,
        upload_job(&old_name, ftp_destination(address, "/incoming")),
    );
    std::fs::rename(&old_name, &new_name).unwrap();
    write_generated_file_from_seed(temp.path(), "2.jpg", 5_000, 7);
    queue.release_source(job, SourceNow::At(new_name.clone()));

    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();
    assert_succeeded(&collected, job);
    assert_eq!(
        std::fs::read(server_root.join("incoming/2.jpg")).unwrap(),
        std::fs::read(&new_name).unwrap()
    );
}

// Windows refuses to rename a file another handle holds open, unless that handle shares it.
#[test]
fn a_file_renamed_while_it_is_being_sent_arrives_whole() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let behavior = ServerBehavior {
        hold_at: Some(HoldAt::Data),
        ..ServerBehavior::default()
    };
    let (address, server) = ScriptedFtpServer::spawn(&server_root, behavior);
    let size = LARGER_THAN_SOCKET_BUFFERS as usize;
    let old_name = write_generated_file(temp.path(), "a.jpg", size);
    let contents = std::fs::read(&old_name).unwrap();
    let new_name = temp.path().join("z.jpg");
    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&old_name, ftp_destination(address, "/incoming")));
    server.wait_until_holding();

    queue.hold_source(job);
    std::fs::rename(&old_name, &new_name).unwrap();
    queue.release_source(job, SourceNow::At(new_name));
    server.release();

    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();
    assert_succeeded(&collected, job);
    assert_eq!(
        std::fs::read(server_root.join("incoming/a.jpg")).unwrap(),
        contents
    );
}

#[test]
fn a_job_held_longer_than_the_server_waits_connects_again_without_a_retry() {
    let temp = tempfile::tempdir().unwrap();
    let server_root = temp.path().join("remote");
    std::fs::create_dir(&server_root).unwrap();
    let idle_limit = Duration::from_millis(500);
    let behavior = ServerBehavior {
        hold_at: Some(HoldAt::Login),
        control_idle_limit: Some(idle_limit),
        ..ServerBehavior::default()
    };
    let (address, server) = ScriptedFtpServer::spawn(&server_root, behavior);
    let source = write_generated_file(temp.path(), "a.jpg", 5_000);
    let (events, event_receiver) = std::sync::mpsc::channel();
    let queue = UploadQueue::start_with(events, quick_options());
    let job = queue.enqueue(upload_job(&source, ftp_destination(address, "/incoming")));
    server.wait_until_holding();

    queue.hold_source(job);
    server.release();
    std::thread::sleep(idle_limit * 3);
    queue.release_source(job, SourceNow::Unchanged);

    let collected = collect_events_until_settled(&event_receiver, 1);
    queue.shutdown();
    assert_succeeded(&collected, job);
    let was_retried = (collected.iter()).any(|event| matches!(event, UploadEvent::Retrying { .. }));
    assert!(!was_retried, "{collected:?}");
}

#[test]
fn a_job_whose_file_was_deleted_fails_saying_so() {
    let temp = tempfile::tempdir().unwrap();
    let (queue, job, events) = waiting_job(temp.path());

    queue.hold_source(job);
    queue.release_source(job, SourceNow::Deleted);
    queue.retry(job);

    let collected = collect_events_until_settled(&events, 1);
    queue.shutdown();
    assert_failed_with(&collected, job, "was deleted");
}
