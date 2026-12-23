use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};

use photorig_transfer::{
    Credential, IfExists, JobId, Protocol, ResolvedDestination, UploadJob, keychain,
};

use rune::CloseResponse;

use super::ftp_server::{ScriptedFtpServer, ServerBehavior};
use super::upload::ftp_preset;
use super::upload_spinner::is_still_to_be_sent;
use super::*;
use crate::problem::Problem;
use crate::send::{SendOptions, Transmit};
use crate::state::{QueuedUpload, UploadMark, UploadPhase};

pub(super) const PASSWORD: &str = "correct horse";
const QUEUE_FILE: &str = "upload-queue.toml";

pub(super) fn keychain_destination(address: SocketAddr, account: &str) -> ResolvedDestination {
    ResolvedDestination {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".into(),
        port: address.port(),
        username: "photographer".into(),
        remote_directory: "/incoming".into(),
        passive_mode: true,
        credential: Credential::Keychain {
            account: account.into(),
        },
        pinned_certificate: None,
    }
}

pub(super) fn address_nobody_listens_on() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

fn server_that_wants_the_password(root: &Path, address: SocketAddr) -> ScriptedFtpServer {
    std::fs::create_dir_all(root.join("incoming")).unwrap();
    ScriptedFtpServer::spawn_on(
        address,
        root,
        ServerBehavior {
            expected_password: Some(PASSWORD.into()),
            ..ServerBehavior::default()
        },
    )
}

fn photos() -> tempfile::TempDir {
    photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ])
}

fn enqueue_as_it_is(
    app: &mut Harness,
    folder: &Path,
    name: &str,
    (address, account): (SocketAddr, &str),
) -> JobId {
    let mut enqueued = None;
    app.runtime.update(|state, _| {
        let photo = state
            .photos
            .records()
            .iter()
            .find(|record| record.path.ends_with(name))
            .unwrap()
            .path
            .clone();
        enqueued = Some(state.uploads.enqueue(QueuedUpload::an_untouched_file(
            photo,
            UploadJob {
                local_path: folder.join(name),
                destination: keychain_destination(address, account),
                remote_file_name: Some(name.into()),
                if_exists: IfExists::Replace,
            },
            name,
            "agency",
        )));
        state
            .uploads
            .marks
            .set_mark(folder.join(name), UploadMark::Sending);
    });
    app.settle();
    enqueued.unwrap()
}

fn queue_text(database: &Path) -> String {
    let queued = crate::saved_state::saved_in(database).upload_queue;
    queued
        .iter()
        .map(|(_, job)| toml::to_string(job).unwrap())
        .collect()
}

fn wait_until_the_queue_lists(app: &mut Harness, names: &[&str]) {
    let database = app.config_file("state.sqlite");
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    app.wait_until("the saved queue lists the jobs", move |_| {
        let text = queue_text(&database);
        names.iter().all(|name| text.contains(name.as_str()))
    });
}

fn assert_the_database_does_not_hold(app: &Harness, secret: &str) {
    for name in ["state.sqlite", "state.sqlite-wal"] {
        let bytes = std::fs::read(app.config_file(name)).unwrap_or_default();
        let holds_it = bytes
            .windows(secret.len())
            .any(|window| window == secret.as_bytes());
        assert!(!holds_it, "{name} holds the secret");
    }
}

fn restart_after(app: Harness, between_runs: impl FnOnce()) -> Harness {
    let Harness { runtime, config } = app;
    drop(runtime);
    between_runs();
    launch_with_config(Options::default(), config)
}

fn job_named<'a>(app: &'a Harness, name: &str) -> &'a crate::state::UploadJobView {
    app.state()
        .uploads
        .jobs()
        .iter()
        .find(|job| job.file_name == name)
        .unwrap_or_else(|| panic!("no job for {name}"))
}

fn listed_names(app: &Harness) -> Vec<String> {
    app.state()
        .uploads
        .jobs()
        .iter()
        .map(|job| job.file_name.clone())
        .collect()
}

fn wait_until_sent(app: &mut Harness, name: &'static str) {
    app.wait_until("the job is sent", move |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.file_name == name && job.phase == UploadPhase::Succeeded)
    });
}

fn photo_path(app: &Harness, name: &str) -> PathBuf {
    app.state()
        .photos
        .records()
        .iter()
        .find(|record| record.path.ends_with(name))
        .unwrap()
        .path
        .clone()
}

#[test]
fn a_queued_job_survives_a_restart_and_is_sent() {
    let account = "a-queued-job-survives";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let server_root = tempfile::tempdir().unwrap();
    let address = address_nobody_listens_on();
    let mut app = open(&folder);
    enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (address, account));
    wait_until_the_queue_lists(&mut app, &["a.jpg", "agency"]);

    let mut reopened = restart_after(app, || {
        server_that_wants_the_password(server_root.path(), address);
    });

    assert_eq!(listed_names(&reopened), ["a.jpg"]);
    wait_until_sent(&mut reopened, "a.jpg");
    assert_eq!(
        std::fs::read(server_root.path().join("incoming/a.jpg")).unwrap(),
        std::fs::read(folder.path().join("a.jpg")).unwrap()
    );
    assert_the_database_does_not_hold(&reopened, PASSWORD);
}

#[test]
fn a_failed_job_survives_with_its_reason_and_can_be_retried() {
    let account = "a-failed-job-survives";
    let folder = photos();
    let server_root = tempfile::tempdir().unwrap();
    let address = {
        let server =
            server_that_wants_the_password(server_root.path(), "127.0.0.1:0".parse().unwrap());
        server.address
    };
    keychain::store_password(account, "the wrong one").unwrap();
    let mut app = open(&folder);
    enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (address, account));
    app.wait_until("the job fails", |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.phase == UploadPhase::Failed)
    });

    let mut reopened = restart_after(app, || {});

    assert!(reopened.state().notices.toast().is_none());
    let failed = job_named(&reopened, "a.jpg");
    assert_eq!(failed.phase, UploadPhase::Failed);
    assert!(
        failed
            .failure
            .as_deref()
            .unwrap_or_default()
            .contains("login refused"),
        "{:?}",
        failed.failure
    );
    let photo = photo_path(&reopened, "a.jpg");
    assert_eq!(
        reopened.state().uploads.marks.mark_of(&photo),
        Some(UploadMark::Failed)
    );
    let job = failed.job;
    keychain::store_password(account, PASSWORD).unwrap();
    reopened.click("nav-uploads");
    reopened.click(&format!("job{}-retry", job.0));
    wait_until_sent(&mut reopened, "a.jpg");
    assert!(server_root.path().join("incoming/a.jpg").is_file());
}

#[test]
fn a_missing_temporary_file_is_prepared_again_from_the_source_photo() {
    let account = "a-missing-temporary-file";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let server_root = tempfile::tempdir().unwrap();
    let address = address_nobody_listens_on();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.select(0);
        state.send_selection(
            keychain_destination(address, account),
            "agency",
            SendOptions {
                transmit: Transmit::SavedAsJpeg,
                resize_long_edge: Some(24),
                ..SendOptions::default()
            },
            false,
        );
    });
    wait_until_the_queue_lists(&mut app, &["is_temporary = true"]);
    let temporary_file = app.queued_uploads()[0].local_path.clone();
    assert!(temporary_file.is_file());

    let mut reopened = restart_after(app, || {
        assert!(!temporary_file.exists(), "the temporary file is gone");
        server_that_wants_the_password(server_root.path(), address);
    });

    wait_until_sent(&mut reopened, "a.jpg");
    let sent = std::fs::read(server_root.path().join("incoming/a.jpg")).unwrap();
    let picture = photorig_preview::decode_jpeg(&sent, None).unwrap();
    assert_eq!(picture.width.max(picture.height), 24);
}

#[test]
fn a_job_waiting_for_the_server_says_why_and_is_taken_up_again_after_a_restart() {
    let account = "a-job-waiting-for";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let address = address_nobody_listens_on();
    let mut app = open(&folder);
    let job = enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (address, account));
    app.wait_until("a waits", move |state| {
        state.uploads.view_of(job).map(|view| view.phase) == Some(UploadPhase::Waiting)
    });
    app.click("nav-uploads");

    assert!(app.shows_text("Waiting for connection"));
    assert!(app.shows_text("host unreachable: 127.0.0.1"));
    assert!(app.shows(&format!("job{}-retry", job.0)));
    assert!(app.shows(&format!("job{}-cancel", job.0)));
    assert_eq!(app.state().uploads.unfinished_count(), 1);
    wait_until_the_queue_lists(&mut app, &["phase = \"retrying\""]);

    let server_root = tempfile::tempdir().unwrap();
    let mut reopened = restart_after(app, || {
        server_that_wants_the_password(server_root.path(), address);
    });

    wait_until_sent(&mut reopened, "a.jpg");
}

#[test]
fn an_upload_restored_for_a_destination_that_moved_meanwhile_fails_without_signing_in() {
    let account = "moved-while-closed-id";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let address = address_nobody_listens_on();
    let mut app = open(&folder);
    enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (address, account));
    wait_until_the_queue_lists(&mut app, &["a.jpg"]);
    let database = app.config_file("state.sqlite");
    let server_root = tempfile::tempdir().unwrap();
    let mut old_server = None;

    let mut reopened = restart_after(app, || {
        let moved = ftp_preset(
            "moved-while-closed",
            "elsewhere.invalid",
            None,
            false,
            false,
        );
        let opened = photorig_state::open_or_start_over(&database);
        opened
            .unwrap()
            .database
            .write::<photorig_state::StateError>(|writing| writing.save_destination(&moved, None))
            .unwrap();
        old_server = Some(server_that_wants_the_password(server_root.path(), address));
    });

    reopened.wait_until("a ends", |state| state.uploads.unfinished_count() == 0);
    let job = job_named(&reopened, "a.jpg");
    assert_eq!(
        job.failure.as_deref(),
        Some("moved-while-closed now points at another server")
    );
    let passwords_offered = &old_server.unwrap().passwords_offered;
    assert!(passwords_offered.lock().unwrap().is_empty());
}

#[test]
fn a_job_whose_source_photo_is_gone_comes_back_failed_with_the_reason() {
    let account = "a-job-whose-source";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let address = address_nobody_listens_on();
    let mut app = open(&folder);
    enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (address, account));
    wait_until_the_queue_lists(&mut app, &["a.jpg"]);

    let reopened = restart_after(app, || {
        std::fs::remove_file(folder.path().join("a.jpg")).unwrap();
    });

    let job = job_named(&reopened, "a.jpg");
    assert_eq!(job.phase, UploadPhase::Failed);
    assert_eq!(job.failure.as_deref(), Some("source file missing"));
}

#[test]
fn a_corrupt_queue_file_starts_empty_with_a_toast_and_is_kept_as_bad() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join(QUEUE_FILE),
        "[[job]\nthis is not a queue",
    )
    .unwrap();

    let app = synthetic_with_config(5, config);

    assert!(app.state().uploads.jobs().is_empty());
    assert!(app.shows_text("Upload queue could not be read"));
    assert!(!app.config_file(QUEUE_FILE).exists());
    assert_eq!(
        std::fs::read_to_string(app.config_file("upload-queue.toml.bad")).unwrap(),
        "[[job]\nthis is not a queue"
    );
}

#[test]
fn marks_come_back_after_a_restart_including_sent() {
    let account = "marks-come-back-after";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let good_root = tempfile::tempdir().unwrap();
    let good = server_that_wants_the_password(good_root.path(), "127.0.0.1:0".parse().unwrap());
    let refusing_root = tempfile::tempdir().unwrap();
    let refusing = ScriptedFtpServer::spawn(
        refusing_root.path(),
        ServerBehavior {
            refuse_login: true,
            ..ServerBehavior::default()
        },
    );
    let unreachable = address_nobody_listens_on();
    let mut app = open(&folder);
    enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (good.address, account));
    wait_until_sent(&mut app, "a.jpg");
    enqueue_as_it_is(&mut app, folder.path(), "b.jpg", (unreachable, account));
    enqueue_as_it_is(
        &mut app,
        folder.path(),
        "c.jpg",
        (refusing.address, account),
    );
    app.wait_until("c fails", |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.file_name == "c.jpg" && job.phase == UploadPhase::Failed)
    });
    wait_until_the_queue_lists(&mut app, &["b.jpg", "c.jpg", "login refused"]);

    let reopened = restart_after(app, || {});

    let uploads = &reopened.state().uploads;
    assert_eq!(
        uploads.marks.mark_of(&photo_path(&reopened, "a.jpg")),
        Some(UploadMark::Sent)
    );
    assert!(is_still_to_be_sent(
        uploads.marks.mark_of(&photo_path(&reopened, "b.jpg"))
    ));
    assert_eq!(
        uploads.marks.mark_of(&photo_path(&reopened, "c.jpg")),
        Some(UploadMark::Failed)
    );
    assert_eq!(listed_names(&reopened), ["b.jpg", "c.jpg"]);
}

#[test]
fn cancelling_one_job_after_a_restart_leaves_the_others_queued() {
    let account = "cancelling-one-job-after";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let address = address_nobody_listens_on();
    let mut app = open(&folder);
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        enqueue_as_it_is(&mut app, folder.path(), name, (address, account));
    }
    wait_until_the_queue_lists(&mut app, &["a.jpg", "b.jpg", "c.jpg"]);
    let mut reopened = restart_after(app, || {});
    assert_eq!(listed_names(&reopened), ["a.jpg", "b.jpg", "c.jpg"]);

    let middle = job_named(&reopened, "b.jpg").job;
    reopened.click("nav-uploads");
    reopened.click(&format!("job{}-cancel", middle.0));

    reopened.wait_until("b is canceled", |state| {
        state
            .uploads
            .view_of(middle)
            .is_some_and(|view| view.phase == UploadPhase::Canceled)
    });
    for name in ["a.jpg", "c.jpg"] {
        assert!(!job_named(&reopened, name).phase.is_finished(), "{name}");
    }
    let database = reopened.config_file("state.sqlite");
    reopened.wait_until("the saved queue drops b", move |_| {
        let text = queue_text(&database);
        text.contains("a.jpg") && text.contains("c.jpg") && !text.contains("b.jpg")
    });
}

#[test]
fn finished_jobs_are_not_restored() {
    let account = "finished-jobs-are-not";
    keychain::store_password(account, PASSWORD).unwrap();
    let folder = photos();
    let server_root = tempfile::tempdir().unwrap();
    let server = server_that_wants_the_password(server_root.path(), "127.0.0.1:0".parse().unwrap());
    let mut app = open(&folder);
    enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (server.address, account));
    wait_until_sent(&mut app, "a.jpg");

    let reopened = restart_after(app, || {});

    assert!(reopened.state().uploads.jobs().is_empty());
    assert!(reopened.queued_uploads().is_empty());
}

#[test]
fn a_problem_shown_while_uploads_restore_still_reaches_the_diagnostics() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(config.path().join(QUEUE_FILE), "not a queue [").unwrap();
    let mut app = synthetic_with_config(5, config);
    app.runtime.update(|state, _| {
        state
            .notices
            .show_failure(Problem::new("Another problem", "with details"));
    });

    let text = app.state().diagnostics_text();

    assert!(text.contains("Upload queue could not be read"), "{text}");
    assert!(text.contains("Another problem"));
}

// never accepts, so a send stays under way; declare it after the app so that it drops first
fn silent_server() -> TcpListener {
    TcpListener::bind("127.0.0.1:0").unwrap()
}

fn enqueue_a_send_to(app: &mut Harness, folder: &Path, server: &TcpListener) -> JobId {
    let address = server.local_addr().unwrap();
    enqueue_as_it_is(app, folder, "a.jpg", (address, "a-send-under-way"))
}

#[test]
fn closing_right_after_a_change_has_the_newest_queue_on_disk() {
    let folder = photos();
    let mut app = open(&folder);
    let server = silent_server();
    enqueue_a_send_to(&mut app, folder.path(), &server);

    assert_eq!(app.runtime.request_close(), CloseResponse::Close);

    assert_eq!(app.queued_uploads().len(), 1);
}

#[test]
fn closing_after_a_failed_save_saves_the_queue_again() {
    let folder = photos();
    let mut app = open(&folder);
    let server = silent_server();
    let refusing = rusqlite::Connection::open(app.config_file("state.sqlite")).unwrap();
    refusing
        .execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON upload_queue
             BEGIN SELECT RAISE(ABORT, 'no room'); END",
        )
        .unwrap();
    let job = enqueue_a_send_to(&mut app, folder.path(), &server);
    app.wait_until("the send is under way and its save has failed", |state| {
        let phase = state.uploads.view_of(job).map(|view| view.phase);
        phase == Some(UploadPhase::Sending)
            && state.diagnostics_text().contains("Upload queue not saved")
    });
    assert!(app.shows_text("Upload queue not saved"));
    app.runtime
        .update(|state, _| state.uploads.save_the_queue_and_wait());
    refusing.execute_batch("DROP TRIGGER full").unwrap();
    app.settle();
    let database = app.config_file("state.sqlite");
    assert!(
        queue_text(&database).is_empty(),
        "nothing changed, so nothing is retried"
    );

    assert_eq!(app.runtime.request_close(), CloseResponse::Close);

    assert_eq!(app.queued_uploads().len(), 1);
}

#[test]
fn a_queued_job_is_refused_a_password_saved_for_another_server() {
    let account = "a-password-for-another-server";
    keychain::store_password_for_host(account, "elsewhere.example", PASSWORD).unwrap();
    let folder = photos();
    let server_root = tempfile::tempdir().unwrap();
    let server = server_that_wants_the_password(server_root.path(), "127.0.0.1:0".parse().unwrap());
    let mut app = open(&folder);

    enqueue_as_it_is(&mut app, folder.path(), "a.jpg", (server.address, account));

    app.wait_until("the job fails", |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.phase == UploadPhase::Failed)
    });
    assert_eq!(
        job_named(&app, "a.jpg").failure.as_deref(),
        Some("the saved password is for another server")
    );
    assert!(!server_root.path().join("incoming/a.jpg").exists());
}
