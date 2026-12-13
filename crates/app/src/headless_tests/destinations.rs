use photorig_transfer::{
    AuthMethod, DestinationPreset, Protocol, ServerIdentity, TransferError, TrustProblem, keychain,
};
use rune_kit::NumberFieldState;

use super::ftp_server::{ScriptedFtpServer, ServerBehavior};
use super::problem_details::shown_details;
use super::ssh_server::HostKeyOnlySshServer;
use super::*;
use crate::problem::Problem;
use crate::state::{ConnectionTest, QueuedUpload};
use crate::upload::connection_test::{TrustAction, TrustPrompt};

const PASSWORD: &str = "correct horse";
const SHOWN_FINGERPRINT: &str = "a3f5c9e1b2d4f607a3f5c9e1b2d4f607a3f5c9e1b2d4f607a3f5c9e1b2d4f607";
const OPENSSH_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

fn server_that_wants_the_password() -> (TempDir, ScriptedFtpServer) {
    let remote = tempfile::tempdir().unwrap();
    let server = ScriptedFtpServer::spawn(
        remote.path(),
        ServerBehavior {
            expected_password: Some(PASSWORD.to_owned()),
            ..ServerBehavior::default()
        },
    );
    (remote, server)
}

fn fill_destination_form(app: &mut Harness, port: u16, password: &str) {
    app.command_key(',');
    app.click("tab-upload");
    app.click("preset-add");
    app.click("preset-name");
    app.type_text("agency");
    app.click("preset-host");
    app.type_text("127.0.0.1");
    app.click("preset-port");
    app.type_text(&port.to_string());
    app.click("preset-user");
    app.type_text("photographer");
    if !password.is_empty() {
        app.click("preset-password");
        app.type_text(password);
    }
    scroll_to_the_bottom_of_the_upload_settings(app);
}

fn scroll_to_the_bottom_of_the_upload_settings(app: &mut Harness) {
    let [left, top, width, height] = app
        .runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("upload-settings"))
        .unwrap()
        .rect;
    app.runtime
        .wheel_xy(left + width / 2.0, top + height / 2.0, 0.0, -600.0);
    app.settle();
}

fn test_result(app: &Harness) -> ConnectionTest {
    app.state().settings_window.upload.draft.test.clone()
}

fn wait_for_the_test_to_finish(app: &mut Harness) {
    app.wait_until("the connection test", |state| {
        !matches!(
            state.settings_window.upload.draft.test,
            ConnectionTest::Running
        )
    });
}

#[test]
fn testing_before_saving_uses_the_typed_password_not_the_keychain() {
    let (_remote, server) = server_that_wants_the_password();
    let mut app = synthetic(5);
    fill_destination_form(&mut app, server.address.port(), PASSWORD);

    app.click("preset-test");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(test_result(&app), ConnectionTest::Connected(None));
    let unsaved_id = app.state().settings_window.upload.draft.id.clone();
    assert!(keychain::password(&unsaved_id).is_err());
}

#[test]
fn a_wrong_typed_password_is_a_refused_login_not_a_missing_one() {
    let (_remote, server) = server_that_wants_the_password();
    let mut app = synthetic(5);
    fill_destination_form(&mut app, server.address.port(), "wrong");

    app.click("preset-test");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(
        test_result(&app),
        ConnectionTest::Failed(Problem::new(
            "Login refused",
            "login refused for photographer on 127.0.0.1"
        ))
    );
}

#[test]
fn testing_with_no_password_typed_or_saved_says_the_password_is_not_saved() {
    let (_remote, server) = server_that_wants_the_password();
    let mut app = synthetic(5);
    fill_destination_form(&mut app, server.address.port(), "");

    app.click("preset-test");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(
        test_result(&app),
        ConnectionTest::Failed(Problem::new(
            "Password not saved",
            "no password saved for this destination"
        ))
    );
    assert!(app.shows_text("Password not saved"));
}

#[test]
fn saving_keeps_the_password_in_the_keychain_under_the_preset_id_through_a_rename() {
    let (_remote, server) = server_that_wants_the_password();
    let mut app = synthetic(5);
    fill_destination_form(&mut app, server.address.port(), PASSWORD);
    app.click("preset-save");
    let id = app.state().upload_presets.presets[0].id.clone();
    assert!(!id.is_empty());
    assert_eq!(keychain::password(&id).unwrap(), PASSWORD);

    app.click("preset-edit0");
    app.click("preset-name");
    app.type_text("2");
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app.click("preset-save");

    let presets = &app.state().upload_presets.presets;
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].name, "agency2");
    assert_eq!(presets[0].id, id);
    assert_eq!(keychain::password(&id).unwrap(), PASSWORD);
    assert!(matches!(
        keychain::password("agency"),
        Err(TransferError::KeychainPasswordMissing { .. })
    ));
    app.click("preset-edit0");
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app.click("preset-test");
    wait_for_the_test_to_finish(&mut app);
    assert_eq!(test_result(&app), ConnectionTest::Connected(None));
}

#[test]
fn removing_a_preset_removes_its_password() {
    let mut app = synthetic(5);
    fill_destination_form(&mut app, 21, PASSWORD);
    app.click("preset-save");
    let id = app.state().upload_presets.presets[0].id.clone();

    app.click("preset-remove0");

    assert!(keychain::password(&id).is_err());
}

#[test]
fn switching_protocol_moves_an_empty_or_default_port_to_the_new_default() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-upload");
    app.click("preset-add");

    let mut ports = Vec::new();
    for protocol in [Protocol::Ftps, Protocol::Sftp, Protocol::Ftp] {
        app.runtime
            .update(|state, _| state.set_preset_protocol(protocol));
        ports.push(app.state().settings_window.upload.draft.port.as_i64());
    }

    assert_eq!(ports, [Some(21), Some(22), Some(21)]);
}

#[test]
fn switching_protocol_keeps_a_port_the_user_chose() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-upload");
    app.click("preset-add");
    app.click("preset-port");
    app.type_text("2121");

    app.runtime
        .update(|state, _| state.set_preset_protocol(Protocol::Sftp));

    assert_eq!(
        app.state().settings_window.upload.draft.port.as_i64(),
        Some(2121)
    );
}

fn app_editing_a_pinned_ftps_destination() -> Harness {
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.upload_presets.presets = vec![DestinationPreset {
            id: "agency-id".into(),
            name: "agency".into(),
            protocol: Protocol::Ftps,
            host: "127.0.0.1".into(),
            port: Some(9),
            user: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            auth: AuthMethod::Password,
            pinned_certificate: None,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
        }];
        state.open_settings(crate::state::SettingsTab::Upload);
        state.start_editing_preset(0);
    });
    app.settle();
    app
}

fn certificate_prompt(problem: TrustProblem) -> ConnectionTest {
    ConnectionTest::Untrusted(TrustPrompt {
        problem,
        identity: ServerIdentity {
            fingerprint: SHOWN_FINGERPRINT.to_owned(),
            subject: Some("ftp.agency.example".to_owned()),
            issuer: Some("ftp.agency.example".to_owned()),
        },
        action: TrustAction::PinCertificate,
    })
}

#[test]
fn an_untrusted_certificate_shows_its_fingerprint_names_and_a_trust_button() {
    let mut app = app_editing_a_pinned_ftps_destination();

    app.runtime.update(|state, _| {
        state.settings_window.upload.draft.test =
            certificate_prompt(TrustProblem::CertificateNotTrusted);
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    assert!(app.shows_text("Certificate not trusted"));
    assert!(app.shows_text("a3f5 c9e1 b2d4 f607 a3f5 c9e1 b2d4 f607"));
    assert!(app.shows_text("ftp.agency.example"));
    assert!(app.runtime.find("preset-trust").is_some());
}

#[test]
fn trusting_pins_the_certificate_to_the_saved_preset_and_tests_again() {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.runtime.update(|state, _| {
        state.settings_window.upload.draft.test =
            certificate_prompt(TrustProblem::CertificateNotTrusted);
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    app.click("preset-trust");

    let saved = std::fs::read_to_string(app.config_file("upload-presets.toml")).unwrap();
    assert!(
        saved.contains(&format!("pinned-certificate = \"{SHOWN_FINGERPRINT}\"")),
        "{saved}"
    );
    assert_eq!(
        app.state().upload_presets.presets[0]
            .pinned_certificate
            .as_deref(),
        Some(SHOWN_FINGERPRINT)
    );
    assert_ne!(
        test_result(&app),
        certificate_prompt(TrustProblem::CertificateNotTrusted)
    );
    wait_for_the_test_to_finish(&mut app);
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    assert!(app.shows_text("Pinned"));
}

#[test]
fn a_pinned_preset_shows_pinned_and_forget_removes_the_pin() {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.runtime.update(|state, _| {
        state.settings_window.upload.draft.pinned_certificate = Some(SHOWN_FINGERPRINT.to_owned());
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    assert!(app.shows_text("Pinned"));

    app.click("preset-forget-pin");

    assert!(!app.shows_text("Pinned"));
    assert_eq!(
        app.state().upload_presets.presets[0].pinned_certificate,
        None
    );
}

#[test]
fn a_certificate_that_changed_offers_the_same_trust_button() {
    let mut app = app_editing_a_pinned_ftps_destination();

    app.runtime.update(|state, _| {
        state.settings_window.upload.draft.test =
            certificate_prompt(TrustProblem::CertificateChanged);
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    assert!(app.shows_text("Certificate changed"));
    assert!(app.runtime.find("preset-trust").is_some());
}

#[test]
fn trusting_a_changed_host_key_replaces_the_remembered_one() {
    let mut app = app_editing_a_pinned_ftps_destination();
    let known_hosts = app.config_file("known_hosts");
    app.runtime.update(|state, _| {
        state.set_preset_protocol(Protocol::Sftp);
        state.settings_window.upload.draft.test = ConnectionTest::Untrusted(TrustPrompt {
            problem: TrustProblem::HostKeyChanged,
            identity: ServerIdentity {
                fingerprint: "SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".to_owned(),
                subject: None,
                issuer: None,
            },
            action: TrustAction::ReplaceHostKey {
                host: "127.0.0.1".to_owned(),
                port: 22,
                key: OPENSSH_KEY.to_owned(),
            },
        });
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    app.click("preset-trust");

    let remembered = std::fs::read_to_string(known_hosts).unwrap();
    assert!(remembered.contains("127.0.0.1 ssh-ed25519"), "{remembered}");
}

fn app_editing_an_sftp_destination_on_an_unknown_host() -> Harness {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.runtime.update(|state, _| {
        state.set_preset_protocol(Protocol::Sftp);
        state.settings_window.upload.draft.test = ConnectionTest::Untrusted(TrustPrompt {
            problem: TrustProblem::HostKeyNotTrusted,
            identity: ServerIdentity {
                fingerprint: "SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".to_owned(),
                subject: None,
                issuer: None,
            },
            action: TrustAction::RememberHostKey {
                host: "127.0.0.1".to_owned(),
                port: 22,
                key: OPENSSH_KEY.to_owned(),
            },
        });
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app
}

#[test]
fn an_unknown_sftp_host_key_shows_its_fingerprint_and_a_trust_button() {
    let app = app_editing_an_sftp_destination_on_an_unknown_host();

    assert!(app.shows_text("Host key not trusted"));
    assert!(app.shows_text("Fingerprint"));
    assert!(app.shows_text("abcd efgh ijkl mnop qrst uvwx yz01 2345"));
    assert!(app.runtime.find("preset-trust").is_some());
}

#[test]
fn trusting_an_unknown_sftp_host_key_remembers_it_and_tests_again() {
    let mut app = app_editing_an_sftp_destination_on_an_unknown_host();
    let known_hosts = app.config_file("known_hosts");

    app.click("preset-trust");

    let remembered = std::fs::read_to_string(known_hosts).unwrap();
    assert!(remembered.contains("127.0.0.1 ssh-ed25519"), "{remembered}");
    assert_ne!(test_result(&app), ConnectionTest::Idle);
    wait_for_the_test_to_finish(&mut app);
    app.runtime.update(|state, _| {
        state.settings_window.upload.draft.test = ConnectionTest::Connected(Some(ServerIdentity {
            fingerprint: "SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".to_owned(),
            subject: None,
            issuer: None,
        }));
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    assert!(app.shows_text("connected"));
    assert!(app.shows_text("Host key"));
    assert!(app.runtime.find("preset-trust").is_none());
}

fn app_shown_the_host_key_of(server: &HostKeyOnlySshServer) -> Harness {
    let mut app = app_editing_an_sftp_destination_on_an_unknown_host();
    let port = server.port;
    let key = server.host_key_in_openssh_form.clone();
    app.runtime.update(move |state, _| {
        state.settings_window.upload.draft.port = NumberFieldState::new(Some(f64::from(port)));
        if let ConnectionTest::Untrusted(prompt) = &mut state.settings_window.upload.draft.test {
            prompt.action = TrustAction::RememberHostKey {
                host: "127.0.0.1".to_owned(),
                port,
                key,
            };
        }
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app
}

#[test]
fn trusting_a_key_that_is_already_stored_leaves_one_line_and_reports_no_problem() {
    let server = HostKeyOnlySshServer::spawn();
    let mut app = app_shown_the_host_key_of(&server);
    let known_hosts = app.config_file("known_hosts");
    let stored_line = format!(
        "[127.0.0.1]:{} {}\n",
        server.port, server.host_key_in_openssh_form
    );
    std::fs::write(&known_hosts, &stored_line).unwrap();

    app.click("preset-trust");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(std::fs::read_to_string(known_hosts).unwrap(), stored_line);
    assert!(!app.shows("toast"));
}

#[test]
fn trusting_a_key_when_another_is_stored_keeps_the_stored_one_and_shows_the_changed_key() {
    let server = HostKeyOnlySshServer::spawn();
    let mut app = app_shown_the_host_key_of(&server);
    let known_hosts = app.config_file("known_hosts");
    let stored_line = format!("[127.0.0.1]:{} {OPENSSH_KEY}\n", server.port);
    std::fs::write(&known_hosts, &stored_line).unwrap();

    app.click("preset-trust");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(std::fs::read_to_string(known_hosts).unwrap(), stored_line);
    assert!(!app.shows("toast"));
    let ConnectionTest::Untrusted(prompt) = test_result(&app) else {
        panic!("expected the changed host key, got {:?}", test_result(&app));
    };
    assert_eq!(prompt.problem, TrustProblem::HostKeyChanged);
    assert_eq!(
        prompt.action,
        TrustAction::ReplaceHostKey {
            host: "127.0.0.1".to_owned(),
            port: server.port,
            key: server.host_key_in_openssh_form.clone(),
        }
    );
}

#[test]
fn a_connected_sftp_test_shows_the_host_key_that_was_trusted() {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.runtime.update(|state, _| {
        state.settings_window.upload.draft.test = ConnectionTest::Connected(Some(ServerIdentity {
            fingerprint: "SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".to_owned(),
            subject: None,
            issuer: None,
        }));
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    assert!(app.shows_text("connected"));
    assert!(app.shows_text("abcd efgh ijkl mnop qrst uvwx yz01 2345"));
    assert!(app.runtime.find("preset-trust").is_none());
}

fn assert_a_refused_upload_opens_its_destination_for_review(
    protocol: Protocol,
    reason: &str,
    trust_problem: TrustProblem,
) {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    let source = folder.path().join("a.jpg");
    app.runtime.update(|state, _| {
        state.upload_presets.presets = vec![DestinationPreset {
            id: "agency-id".into(),
            name: "agency".into(),
            protocol,
            host: "127.0.0.1".into(),
            port: Some(9),
            user: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            auth: AuthMethod::Password,
            pinned_certificate: None,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
        }];
        let destination = state.upload_presets.presets[0].resolve().unwrap();
        let job = state.uploads.enqueue(QueuedUpload::an_untouched_file(
            state.records[0].path.clone(),
            photorig_transfer::UploadJob {
                local_path: source,
                destination,
                remote_file_name: None,
                if_exists: Default::default(),
            },
            "a.jpg",
            "agency",
        ));
        let refusal = photorig_transfer::UploadEvent::Failed {
            job,
            file_name: "a.jpg".to_owned(),
            reason: reason.to_owned(),
            trust_problem: Some(trust_problem),
        };
        state
            .uploads
            .sink()
            .deliver(crate::upload::work::WorkNotice::Queue(refusal));
    });

    app.wait_until("the destination to open for review", |state| {
        state.settings_window.upload.editing
            && state.settings_window.upload.draft.original_name.as_deref() == Some("agency")
    });

    assert!(matches!(
        app.state().overlay,
        crate::state::Overlay::Settings
    ));
}

#[test]
fn an_upload_refused_for_its_certificate_opens_that_destination_for_review() {
    assert_a_refused_upload_opens_its_destination_for_review(
        Protocol::Ftps,
        "the certificate of 127.0.0.1 is not trusted",
        TrustProblem::CertificateNotTrusted,
    );
}

#[test]
fn an_upload_refused_for_its_host_key_opens_that_destination_for_review() {
    assert_a_refused_upload_opens_its_destination_for_review(
        Protocol::Sftp,
        "the host key of 127.0.0.1 is not trusted",
        TrustProblem::HostKeyNotTrusted,
    );
}

#[test]
fn a_failed_connection_test_reads_short_with_the_whole_reason_behind_the_icon() {
    let reason = "the server rejected the request: 501 Your request does not meet the configured security requirements";
    let mut app = synthetic(5);
    fill_destination_form(&mut app, 21, "secret");
    app.runtime.update(|state, _| {
        state.settings_window.upload.draft.test =
            ConnectionTest::Failed(Problem::new("Connection failed", reason));
    });
    app.settle();
    assert!(app.shows_text("Connection failed") && !app.shows_text(reason));

    app.click("preset-test-details");

    assert_eq!(shown_details(&app).as_deref(), Some(reason));
}

#[test]
fn an_unreadable_presets_file_is_kept_as_bad_and_reported() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("upload-presets.toml"),
        "[[preset]\nname = \"acme",
    )
    .unwrap();

    let app = synthetic_with_config(5, config);

    assert!(app.state().upload_presets.presets.is_empty());
    assert!(app.shows_text("Upload destinations could not be read"));
    assert!(!app.config_file("upload-presets.toml").exists());
    assert_eq!(
        std::fs::read_to_string(app.config_file("upload-presets.toml.bad")).unwrap(),
        "[[preset]\nname = \"acme"
    );
}
