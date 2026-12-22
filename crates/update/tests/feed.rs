use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use photorig_update::{
    DownloadProgress, InstallKind, UpdateCheck, UpdateError, UpdateFeed, check_for_update,
    download_update,
};

struct TestKey {
    public_key: String,
    secret_key: minisign::SecretKey,
}

impl TestKey {
    fn generate() -> Self {
        let pair = minisign::KeyPair::generate_unencrypted_keypair().expect("key generation works");
        let public_box = pair.pk.to_box().expect("public key boxes").to_string();
        Self {
            public_key: STANDARD.encode(public_box),
            secret_key: pair.sk,
        }
    }

    fn sign(&self, bytes: &[u8]) -> String {
        let signature = minisign::sign(
            None,
            &self.secret_key,
            Cursor::new(bytes),
            Some("timestamp:0\tfile:package"),
            Some("signature from cargo-packager secret key"),
        )
        .expect("signing works");
        STANDARD.encode(signature.to_string())
    }
}

type ServedFiles = Arc<Mutex<HashMap<String, VecDeque<Vec<u8>>>>>;

struct FakeReleaseServer {
    base_url: String,
    files: ServedFiles,
    requests: Arc<AtomicUsize>,
}

impl FakeReleaseServer {
    fn start() -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("a local port is free");
        let port = server
            .server_addr()
            .to_ip()
            .expect("the server listens on IP")
            .port();
        let files = ServedFiles::default();
        let requests = Arc::new(AtomicUsize::new(0));
        let served = Arc::clone(&files);
        let counted = Arc::clone(&requests);
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                counted.fetch_add(1, Ordering::SeqCst);
                let body = served
                    .lock()
                    .expect("the file table is not poisoned")
                    .get_mut(request.url())
                    .and_then(next_body);
                let response = match body {
                    Some(body) => {
                        tiny_http::Response::from_data(body).with_chunked_threshold(usize::MAX)
                    }
                    None => {
                        tiny_http::Response::from_data(b"not found".to_vec()).with_status_code(404)
                    }
                };
                let _ = request.respond(response);
            }
        });
        Self {
            base_url: format!("http://127.0.0.1:{port}"),
            files,
            requests,
        }
    }

    fn serve(&self, path: &str, body: Vec<u8>) {
        self.files
            .lock()
            .expect("the file table is not poisoned")
            .insert(path.to_owned(), VecDeque::from([body]));
    }

    fn serve_once_before_that(&self, path: &str, body: Vec<u8>) {
        self.files
            .lock()
            .expect("the file table is not poisoned")
            .get_mut(path)
            .expect("the path is served")
            .push_front(body);
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    fn request_count(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

fn next_body(bodies: &mut VecDeque<Vec<u8>>) -> Option<Vec<u8>> {
    match bodies.len() {
        1 => bodies.front().cloned(),
        _ => bodies.pop_front(),
    }
}

struct Release {
    package_bytes: Vec<u8>,
    signature: String,
}

fn signed_release(key: &TestKey) -> Release {
    let package_bytes: Vec<u8> = (0..700_000u32).map(|index| (index % 251) as u8).collect();
    let signature = key.sign(&package_bytes);
    Release {
        package_bytes,
        signature,
    }
}

fn older_release(key: &TestKey) -> Release {
    let package_bytes = b"an earlier release with a known hole".to_vec();
    let signature = key.sign(&package_bytes);
    Release {
        package_bytes,
        signature,
    }
}

fn manifest(version: &str, packages: &str) -> Vec<u8> {
    format!(
        r#"{{"version": "{version}", "notes": "* Faster previews", "pub_date": "2026-12-09T10:00:00Z", {packages}}}"#
    )
    .into_bytes()
}

fn rpm_entry(server: &FakeReleaseServer, signature: &str) -> String {
    format!(
        r#""linux-x86_64-rpm": {{"url": "{}", "signature": "{signature}", "format": "rpm"}}"#,
        server.url("/photorig.rpm")
    )
}

fn appimage_entry(server: &FakeReleaseServer, signature: &str) -> String {
    format!(
        r#""platforms": {{"linux-x86_64": {{"url": "{}", "signature": "{signature}", "format": "appimage"}}}}"#,
        server.url("/photorig.AppImage")
    )
}

fn publish_manifest(server: &FakeReleaseServer, key: &TestKey, manifest: Vec<u8>) {
    server.serve("/latest.json.sig", key.sign(&manifest).into_bytes());
    server.serve("/latest.json", manifest);
}

fn publish_rpm_release(
    server: &FakeReleaseServer,
    key: &TestKey,
    version: &str,
    release: &Release,
) {
    publish_manifest(
        server,
        key,
        manifest(version, &rpm_entry(server, &release.signature)),
    );
    server.serve("/photorig.rpm", release.package_bytes.clone());
}

fn feed(server: &FakeReleaseServer, key: &TestKey) -> UpdateFeed {
    UpdateFeed::new(&server.url("/latest.json"), &key.public_key).expect("the test key decodes")
}

fn rpm_install() -> InstallKind {
    InstallKind::Rpm {
        executable: PathBuf::from("/usr/bin/photorig"),
    }
}

fn expect_available(check: Result<UpdateCheck, UpdateError>) -> photorig_update::AvailableUpdate {
    match check {
        Ok(UpdateCheck::Available(update)) => *update,
        other => panic!("expected an available update, got {other:?}"),
    }
}

#[test]
fn the_same_version_is_up_to_date() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.2.0", &signed_release(&key));

    let check = check_for_update(&feed(&server, &key), "0.2.0", &rpm_install());

    assert!(matches!(check, Ok(UpdateCheck::UpToDate)));
}

#[test]
fn a_newer_release_is_offered_with_its_notes() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.2.0", &signed_release(&key));

    let update = expect_available(check_for_update(
        &feed(&server, &key),
        "0.1.0",
        &rpm_install(),
    ));

    assert_eq!(update.version, "0.2.0");
    assert_eq!(update.notes, "* Faster previews");
}

#[test]
fn a_newer_release_downloads_verified_with_progress() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    let release = signed_release(&key);
    publish_rpm_release(&server, &key, "0.2.0", &release);
    let feed = feed(&server, &key);
    let update = expect_available(check_for_update(&feed, "0.1.0", &rpm_install()));
    let (progress_sender, progress) = mpsc::channel();

    let downloaded =
        download_update(&feed, &update, &progress_sender).expect("the download verifies");

    assert_eq!(
        std::fs::read(downloaded.path()).expect("the download is on disk"),
        release.package_bytes
    );
    assert!(downloaded.path().to_string_lossy().ends_with(".rpm"));
    let reports: Vec<DownloadProgress> = progress.try_iter().collect();
    let total = release.package_bytes.len() as u64;
    assert_eq!(
        reports.first(),
        Some(&DownloadProgress {
            received_bytes: 0,
            total_bytes: Some(total)
        })
    );
    assert_eq!(
        reports.last(),
        Some(&DownloadProgress {
            received_bytes: total,
            total_bytes: Some(total)
        })
    );
}

#[test]
fn a_prerelease_in_the_feed_is_ignored() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.3.0-beta.1", &signed_release(&key));

    let check = check_for_update(&feed(&server, &key), "0.2.0", &rpm_install());

    assert!(matches!(check, Ok(UpdateCheck::UpToDate)));
}

#[test]
fn an_older_release_in_the_feed_is_never_a_downgrade() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.1.0", &signed_release(&key));

    let check = check_for_update(&feed(&server, &key), "0.2.0", &rpm_install());

    assert!(matches!(check, Ok(UpdateCheck::UpToDate)));
}

#[test]
fn a_development_build_makes_no_request() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.2.0", &signed_release(&key));

    let check = check_for_update(&feed(&server, &key), "0.0.0-dev.gabc1234", &rpm_install());

    assert!(matches!(check, Err(UpdateError::DevelopmentBuild)));
    assert_eq!(server.request_count(), 0);
}

#[test]
fn a_download_signed_by_another_key_is_rejected_and_discarded() {
    let key = TestKey::generate();
    let stranger = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.2.0", &signed_release(&stranger));
    let feed = feed(&server, &key);
    let update = expect_available(check_for_update(&feed, "0.1.0", &rpm_install()));
    let (progress_sender, _progress) = mpsc::channel();

    let download = download_update(&feed, &update, &progress_sender);

    assert!(matches!(download, Err(UpdateError::SignatureMismatch)));
}

#[test]
fn a_download_changed_after_signing_is_rejected() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    let release = signed_release(&key);
    publish_rpm_release(&server, &key, "0.2.0", &release);
    let mut tampered = release.package_bytes.clone();
    tampered[1234] ^= 1;
    server.serve("/photorig.rpm", tampered);
    let feed = feed(&server, &key);
    let update = expect_available(check_for_update(&feed, "0.1.0", &rpm_install()));
    let (progress_sender, _progress) = mpsc::channel();

    let download = download_update(&feed, &update, &progress_sender);

    assert!(matches!(download, Err(UpdateError::SignatureMismatch)));
}

#[test]
fn an_older_genuine_package_behind_a_signed_manifest_is_rejected() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.2.0", &signed_release(&key));
    server.serve("/photorig.rpm", older_release(&key).package_bytes);
    let feed = feed(&server, &key);
    let update = expect_available(check_for_update(&feed, "0.1.0", &rpm_install()));
    let (progress_sender, _progress) = mpsc::channel();

    let download = download_update(&feed, &update, &progress_sender);

    assert!(matches!(download, Err(UpdateError::SignatureMismatch)));
}

#[test]
fn a_manifest_rewritten_to_pass_off_an_older_package_offers_nothing() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.2.0", &signed_release(&key));
    server.serve(
        "/latest.json",
        manifest("0.9.0", &rpm_entry(&server, &older_release(&key).signature)),
    );

    let check = check_for_update(&feed(&server, &key), "0.1.0", &rpm_install());

    assert!(matches!(check, Err(UpdateError::UnverifiedManifest)));
    assert_eq!(server.request_count(), 4, "one retry, then give up");
}

#[test]
fn a_manifest_signed_by_another_key_offers_nothing() {
    let key = TestKey::generate();
    let stranger = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &stranger, "0.2.0", &signed_release(&key));

    let check = check_for_update(&feed(&server, &key), "0.1.0", &rpm_install());

    assert!(matches!(check, Err(UpdateError::UnverifiedManifest)));
}

#[test]
fn a_manifest_without_a_signature_offers_nothing() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    let release = signed_release(&key);
    server.serve(
        "/latest.json",
        manifest("0.2.0", &rpm_entry(&server, &release.signature)),
    );

    let check = check_for_update(&feed(&server, &key), "0.1.0", &rpm_install());

    assert!(matches!(check, Err(UpdateError::UnsignedManifest)));
}

#[test]
fn a_signature_file_that_holds_no_signature_offers_nothing() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_rpm_release(&server, &key, "0.2.0", &signed_release(&key));
    server.serve("/latest.json.sig", b"<html>rate limited</html>".to_vec());

    let check = check_for_update(&feed(&server, &key), "0.1.0", &rpm_install());

    assert!(matches!(check, Err(UpdateError::UnverifiedManifest)));
}

#[test]
fn a_release_published_between_the_two_requests_is_found_on_the_second_try() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    let release = signed_release(&key);
    publish_rpm_release(&server, &key, "0.3.0", &release);
    server.serve_once_before_that(
        "/latest.json",
        manifest("0.2.0", &rpm_entry(&server, &release.signature)),
    );

    let update = expect_available(check_for_update(
        &feed(&server, &key),
        "0.1.0",
        &rpm_install(),
    ));

    assert_eq!(update.version, "0.3.0");
}

#[test]
fn a_release_without_a_package_for_this_computer_is_an_error() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    let release = signed_release(&key);
    publish_manifest(
        &server,
        &key,
        manifest("0.2.0", &appimage_entry(&server, &release.signature)),
    );

    let check = check_for_update(&feed(&server, &key), "0.1.0", &rpm_install());

    assert!(matches!(
        check,
        Err(UpdateError::NoPackageForThisComputer { .. })
    ));
}

#[test]
fn an_unreachable_server_is_an_error_value() {
    let key = TestKey::generate();
    let unused_port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("a local port is free")
        .local_addr()
        .expect("the port has an address")
        .port();
    let feed = UpdateFeed::new(
        &format!("http://127.0.0.1:{unused_port}/latest.json"),
        &key.public_key,
    )
    .expect("the test key decodes");

    let check = check_for_update(&feed, "0.1.0", &rpm_install());

    assert!(matches!(check, Err(UpdateError::Unreachable { .. })));
}

#[test]
fn a_missing_feed_reports_the_status() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();

    let check = check_for_update(&feed(&server, &key), "0.1.0", &rpm_install());

    assert!(matches!(
        check,
        Err(UpdateError::UnexpectedStatus { status: 404 })
    ));
}

#[test]
fn a_feed_that_is_not_json_is_malformed() {
    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    publish_manifest(&server, &key, b"<html>rate limited</html>".to_vec());

    let check = check_for_update(&feed(&server, &key), "0.1.0", &rpm_install());

    assert!(matches!(check, Err(UpdateError::MalformedManifest { .. })));
}

#[cfg(target_os = "linux")]
#[test]
fn an_appimage_update_replaces_the_appimage_file_and_relaunches_it() {
    use std::os::unix::fs::PermissionsExt;

    use photorig_update::{InstallOutcome, Relaunch, install_update};

    let key = TestKey::generate();
    let server = FakeReleaseServer::start();
    let release = signed_release(&key);
    publish_manifest(
        &server,
        &key,
        manifest("0.2.0", &appimage_entry(&server, &release.signature)),
    );
    server.serve("/photorig.AppImage", release.package_bytes.clone());
    let install_folder = tempfile::tempdir().expect("temp dir");
    let appimage = install_folder.path().join("PhotoRig.AppImage");
    std::fs::write(&appimage, b"old version").expect("write the old AppImage");
    std::fs::set_permissions(&appimage, std::fs::Permissions::from_mode(0o755))
        .expect("make it executable");
    let install_kind = InstallKind::AppImage {
        file: appimage.clone(),
    };
    let feed = feed(&server, &key);
    let update = expect_available(check_for_update(&feed, "0.1.0", &install_kind));
    let (progress_sender, _progress) = mpsc::channel();
    let downloaded =
        download_update(&feed, &update, &progress_sender).expect("the download verifies");

    let outcome = install_update(downloaded).expect("the AppImage is replaced");

    assert_eq!(
        outcome,
        InstallOutcome::ReadyToRelaunch(Relaunch {
            program: appimage.clone(),
        })
    );
    assert_eq!(
        std::fs::read(&appimage).expect("read the new AppImage"),
        release.package_bytes
    );
    let mode = std::fs::metadata(&appimage)
        .expect("the AppImage exists")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
}
