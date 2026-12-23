use std::net::TcpListener;
use std::path::Path;

use photorig_transfer::{
    AuthMethod, DestinationPreset, IfExists, JobId, Protocol, ServerIdentity, TransferError,
    TrustProblem, UploadJob, keychain,
};
use rune_kit::NumberFieldState;

use super::ftp_server::{ScriptedFtpServer, ServerBehavior};
use super::ftps_server::SelfSignedFtpsServer;
use super::problem_details::shown_details;
use super::ssh_server::HostKeyOnlySshServer;
use super::*;
use crate::problem::Problem;
use crate::send::SendOptions;
use crate::state::{ConnectionTest, Overlay, QueuedUpload, SignInChoice, UploadPhase};
use crate::upload::connection_test::{TestOutcome, TrustAction, TrustPrompt};
use crate::upload::work::WorkNotice;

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
    app.state()
        .overlay
        .settings_window()
        .unwrap()
        .upload
        .draft
        .test
        .clone()
}

fn wait_for_the_test_to_finish(app: &mut Harness) {
    app.wait_until("the connection test", |state| {
        !matches!(state.preset_draft().unwrap().test, ConnectionTest::Running)
    });
}

#[test]
fn a_destination_field_ends_inside_the_area_that_clips_it() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-upload");
    app.click("preset-add");

    let right_edge = |key: &str| {
        let elements = app.runtime.elements();
        let [left, _, width, _] = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap()
            .rect;
        left + width
    };
    assert!(right_edge("preset-host") < right_edge("upload-settings"));
}

#[test]
fn testing_before_saving_uses_the_typed_password_not_the_keychain() {
    let (_remote, server) = server_that_wants_the_password();
    let mut app = synthetic(5);
    fill_destination_form(&mut app, server.address.port(), PASSWORD);

    app.click("preset-test");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(test_result(&app), ConnectionTest::Connected(None));
    let unsaved_id = app
        .state()
        .overlay
        .settings_window()
        .unwrap()
        .upload
        .draft
        .id
        .clone();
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
    let id = app.state().uploads_ui.presets().presets[0].id.clone();
    assert!(!id.is_empty());
    assert_eq!(keychain::password(&id).unwrap(), PASSWORD);

    app.click("preset-edit0");
    app.click("preset-name");
    app.type_text("2");
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app.click("preset-save");

    let presets = &app.state().uploads_ui.presets().presets;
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
fn a_saved_password_follows_a_new_host_the_user_names_without_retyping_it() {
    let (_remote, server) = server_that_wants_the_password();
    let mut app = synthetic(5);
    fill_destination_form(&mut app, server.address.port(), PASSWORD);
    app.click("preset-save");
    let id = app.state().uploads_ui.presets().presets[0].id.clone();
    app.click("preset-edit0");
    app.click("preset-host");
    app.command_key('a');
    app.type_text("localhost");
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    app.click("preset-test");
    wait_for_the_test_to_finish(&mut app);
    assert_eq!(test_result(&app), ConnectionTest::Connected(None));
    app.click("preset-save");

    assert_eq!(
        keychain::password_for_host(&id, "localhost").unwrap(),
        PASSWORD
    );
    assert!(matches!(
        keychain::password_for_host(&id, "127.0.0.1"),
        Err(TransferError::PasswordForAnotherHost)
    ));
}

#[test]
fn removing_a_preset_removes_its_password() {
    let mut app = synthetic(5);
    fill_destination_form(&mut app, 21, PASSWORD);
    app.click("preset-save");
    let id = app.state().uploads_ui.presets().presets[0].id.clone();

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
        ports.push(
            app.state()
                .overlay
                .settings_window()
                .unwrap()
                .upload
                .draft
                .port
                .as_i64(),
        );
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
        app.state()
            .overlay
            .settings_window()
            .unwrap()
            .upload
            .draft
            .port
            .as_i64(),
        Some(2121)
    );
}

fn app_editing_a_pinned_ftps_destination() -> Harness {
    let mut app = synthetic(5);
    app.keep_destinations(vec![DestinationPreset {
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
    }]);
    app.runtime.update(|state, _| {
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
        state.preset_draft_mut().unwrap().test =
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
fn a_certificate_is_not_shown_as_pinned_when_the_destination_names_another_server_by_now() {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.database()
        .write::<photorig_state::StateError>(|writing| {
            writing
                .change_destination("agency-id", |preset| preset.host = "moved.example".into())?;
            Ok(())
        })
        .unwrap();
    app.runtime.update(|state, _| {
        state.preset_draft_mut().unwrap().test =
            certificate_prompt(TrustProblem::CertificateNotTrusted);
        state.trust_the_shown_identity();
    });
    app.settle();

    assert!(app.shows_text("Upload destinations not saved"));
    let shown = &app.state().uploads_ui.presets().presets[0];
    assert_eq!(shown.pinned_certificate, None);
}

#[test]
fn trusting_pins_the_certificate_to_the_saved_preset_and_tests_again() {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.runtime.update(|state, _| {
        state.preset_draft_mut().unwrap().test =
            certificate_prompt(TrustProblem::CertificateNotTrusted);
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    app.click("preset-trust");

    let saved = app.saved_state().destinations;
    assert_eq!(
        saved[0].0.pinned_certificate.as_deref(),
        Some(SHOWN_FINGERPRINT)
    );
    assert_eq!(
        app.state().uploads_ui.presets().presets[0]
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
        state.preset_draft_mut().unwrap().pinned_certificate = Some(SHOWN_FINGERPRINT.to_owned());
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    assert!(app.shows_text("Pinned"));

    app.click("preset-forget-pin");

    assert!(!app.shows_text("Pinned"));
    assert_eq!(
        app.state().uploads_ui.presets().presets[0].pinned_certificate,
        None
    );
}

#[test]
fn a_certificate_that_changed_offers_the_same_trust_button() {
    let mut app = app_editing_a_pinned_ftps_destination();

    app.runtime.update(|state, _| {
        state.preset_draft_mut().unwrap().test =
            certificate_prompt(TrustProblem::CertificateChanged);
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    assert!(app.shows_text("Certificate changed"));
    assert!(app.runtime.find("preset-trust").is_some());
}

fn remember_the_host_key(app: &Harness, port: u16, key: &str) {
    app.database()
        .write::<photorig_state::StateError>(|writing| {
            writing.trust_host_key("127.0.0.1", port, key, None)
        })
        .unwrap();
}

fn remembered_host_keys(app: &Harness) -> String {
    app.database().known_hosts().unwrap()
}

fn fingerprint_of_the_remembered_key(app: &Harness, port: u16) -> String {
    let trusted = photorig_state::trusted_host_keys(app.config_file("state.sqlite"), None);
    trusted.fingerprint_for("127.0.0.1", port).unwrap().unwrap()
}

#[test]
fn trusting_a_changed_host_key_replaces_the_remembered_one() {
    let server = HostKeyOnlySshServer::spawn();
    let mut app = app_shown_the_host_key_of(&server);
    remember_the_host_key(&app, server.port, OPENSSH_KEY);
    let replaced = fingerprint_of_the_remembered_key(&app, server.port);
    app.runtime.update(|state, _| {
        state.set_preset_protocol(Protocol::Sftp);
        state.preset_draft_mut().unwrap().test = ConnectionTest::Untrusted(TrustPrompt {
            problem: TrustProblem::HostKeyChanged,
            identity: ServerIdentity {
                fingerprint: "SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".to_owned(),
                subject: None,
                issuer: None,
            },
            action: TrustAction::ReplaceHostKey {
                host: "127.0.0.1".to_owned(),
                port: server.port,
                key: server.host_key_in_openssh_form.clone(),
                replaced_fingerprint: replaced,
            },
        });
    });
    app.settle();
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    app.click("preset-trust");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(
        remembered_host_keys(&app),
        format!(
            "[127.0.0.1]:{} {}",
            server.port, server.host_key_in_openssh_form
        )
    );
}

fn app_editing_an_sftp_destination_on_an_unknown_host() -> Harness {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.runtime.update(|state, _| {
        state.set_preset_protocol(Protocol::Sftp);
        state.preset_draft_mut().unwrap().test = ConnectionTest::Untrusted(TrustPrompt {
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

    app.click("preset-trust");

    let remembered = remembered_host_keys(&app);
    assert!(remembered.contains("127.0.0.1 ssh-ed25519"), "{remembered}");
    assert_ne!(test_result(&app), ConnectionTest::Idle);
    wait_for_the_test_to_finish(&mut app);
    app.runtime.update(|state, _| {
        state.preset_draft_mut().unwrap().test = ConnectionTest::Connected(Some(ServerIdentity {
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
        state.preset_draft_mut().unwrap().port = NumberFieldState::new(Some(f64::from(port)));
        if let ConnectionTest::Untrusted(prompt) = &mut state.preset_draft_mut().unwrap().test {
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
    remember_the_host_key(&app, server.port, &server.host_key_in_openssh_form);
    let stored_line = remembered_host_keys(&app);

    app.click("preset-trust");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(remembered_host_keys(&app), stored_line);
    assert!(!app.shows("toast"));
}

#[test]
fn trusting_a_key_when_another_is_stored_keeps_the_stored_one_and_shows_the_changed_key() {
    let server = HostKeyOnlySshServer::spawn();
    let mut app = app_shown_the_host_key_of(&server);
    remember_the_host_key(&app, server.port, OPENSSH_KEY);
    let stored_line = remembered_host_keys(&app);
    let remembered_fingerprint = fingerprint_of_the_remembered_key(&app, server.port);

    app.click("preset-trust");
    wait_for_the_test_to_finish(&mut app);

    assert_eq!(remembered_host_keys(&app), stored_line);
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
            replaced_fingerprint: remembered_fingerprint,
        }
    );
}

#[test]
fn a_connected_sftp_test_shows_the_host_key_that_was_trusted() {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.runtime.update(|state, _| {
        state.preset_draft_mut().unwrap().test = ConnectionTest::Connected(Some(ServerIdentity {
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

fn refuse_an_upload(
    app: &mut Harness,
    protocol: Protocol,
    reason: &str,
    trust_problem: TrustProblem,
) {
    app.runtime.update(|state, _| {
        let source = state.photos.records()[0].path.clone();
        state.uploads_ui.stage_presets(vec![DestinationPreset {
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
        }]);
        let destination = state.uploads_ui.presets().presets[0].resolve().unwrap();
        let job = state.uploads.enqueue(QueuedUpload::an_untouched_file(
            source.clone(),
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
        state.uploads.sink().deliver(WorkNotice::Queue(refusal));
    });
    app.settle();
}

fn refuse_an_upload_for_its_certificate(app: &mut Harness) {
    refuse_an_upload(
        app,
        Protocol::Ftps,
        "the certificate of 127.0.0.1 is not trusted",
        TrustProblem::CertificateNotTrusted,
    );
}

fn one_photo_app() -> (TempDir, Harness) {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let app = open(&folder);
    (folder, app)
}

fn assert_a_refused_upload_opens_its_destination_for_review(
    protocol: Protocol,
    reason: &str,
    trust_problem: TrustProblem,
) {
    let (_folder, mut app) = one_photo_app();

    refuse_an_upload(&mut app, protocol, reason, trust_problem);
    app.wait_until("the destination to open for review", |state| {
        state
            .preset_draft()
            .is_some_and(|draft| draft.original_name.as_deref() == Some("agency"))
    });

    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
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
fn an_untrusted_upload_opens_its_review_without_an_upload_failed_notice() {
    let (_folder, mut app) = one_photo_app();

    refuse_an_upload_for_its_certificate(&mut app);
    app.wait_until("the destination to open for review", |state| {
        state
            .preset_draft()
            .is_some_and(|draft| draft.original_name.as_deref() == Some("agency"))
    });

    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    assert!(app.state().notices.toast().is_none());
    assert!(!app.shows_text("Upload failed"));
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
        state.preset_draft_mut().unwrap().test =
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

    assert!(app.state().uploads_ui.presets().presets.is_empty());
    assert!(app.shows_text("Upload destinations could not be read"));
    assert!(!app.config_file("upload-presets.toml").exists());
    assert_eq!(
        std::fs::read_to_string(app.config_file("upload-presets.toml.bad")).unwrap(),
        "[[preset]\nname = \"acme"
    );
}

fn testing_a_destination() -> Harness {
    let mut app = synthetic(3);
    fill_destination_form(&mut app, 21, "secret");
    app.runtime.update(|state, _| {
        state.preset_draft_mut().unwrap().test = ConnectionTest::Running;
    });
    app
}

fn deliver_the_test_result(app: &mut Harness, outcome: TestOutcome) {
    app.runtime.update(|state, _| {
        state.uploads.sink().deliver(WorkNotice::ConnectionTested {
            preset: "agency".to_owned(),
            outcome,
        });
    });
    app.settle();
}

fn refused_login() -> TestOutcome {
    TestOutcome::Failed(Problem::new("Login refused", "530 Login incorrect"))
}

#[test]
fn a_test_result_arriving_under_the_template_editor_shows_when_the_editor_closes() {
    let mut app = testing_a_destination();
    app.click("tab-metadata");
    app.click("template-edit");

    deliver_the_test_result(&mut app, refused_login());
    app.click("editor-close");
    app.click("tab-upload");
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    assert!(app.shows_text("Login refused"));
}

#[test]
fn a_test_result_arriving_after_settings_closed_is_dropped() {
    let mut app = testing_a_destination();
    app.click("close-settings");

    deliver_the_test_result(&mut app, refused_login());

    assert!(matches!(app.state().overlay.top, Overlay::None));
    fill_destination_form(&mut app, 21, "secret");
    assert!(!app.shows("preset-test-result"));
}

fn app_that_closed_a_review(test_when_closed: ConnectionTest) -> (TempDir, Harness) {
    let (folder, mut app) = one_photo_app();
    refuse_an_upload_for_its_certificate(&mut app);
    app.wait_until("the connection test", |state| {
        state
            .preset_draft()
            .is_some_and(|draft| draft.test != ConnectionTest::Running)
    });
    app.runtime.update(|state, _| {
        state.preset_draft_mut().unwrap().test = test_when_closed;
    });
    app.settle();
    app.click("close-settings");
    (folder, app)
}

#[test]
fn a_dismissed_trust_review_stays_closed_when_the_next_upload_is_refused() {
    let (_folder, mut app) =
        app_that_closed_a_review(certificate_prompt(TrustProblem::CertificateNotTrusted));

    refuse_an_upload_for_its_certificate(&mut app);

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn a_review_closed_mid_test_stays_closed_when_the_test_ends_untrusted() {
    let (_folder, mut app) = app_that_closed_a_review(ConnectionTest::Running);
    let ConnectionTest::Untrusted(prompt) = certificate_prompt(TrustProblem::CertificateNotTrusted)
    else {
        panic!("a certificate prompt is untrusted");
    };
    deliver_the_test_result(&mut app, TestOutcome::Untrusted(prompt));

    refuse_an_upload_for_its_certificate(&mut app);

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn a_review_opening_over_the_template_editor_keeps_the_unsaved_edit() {
    let (_folder, mut app) = one_photo_app();
    app.command_key('t');
    app.click("template-new");
    app.click("value-headline");
    app.type_text("Cup final");

    refuse_an_upload_for_its_certificate(&mut app);
    app.runtime.update(|state, _| {
        state.ask_before_closing();
    });
    app.settle();

    assert!(app.shows("unsaved-prompt"));
}

#[test]
fn a_retry_after_trust_connects_with_the_certificate_that_was_pinned() {
    let server = SelfSignedFtpsServer::spawn_refusing_the_login();
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    let preset = DestinationPreset {
        id: "agency-id".into(),
        name: "agency".into(),
        protocol: Protocol::Ftps,
        host: "127.0.0.1".into(),
        port: Some(server.port),
        user: "photographer".into(),
        remote_directory: String::new(),
        passive_mode: true,
        auth: AuthMethod::Password,
        pinned_certificate: None,
        auto_send_tagged: false,
        include_xmp_sidecar: false,
        default_destination: false,
    };
    keychain::store_password(&preset.id, PASSWORD).unwrap();
    let destination = preset.resolve().unwrap();
    app.keep_destinations(vec![preset]);
    app.runtime.update(move |state, _| {
        state.send_selection(destination, "agency", SendOptions::default(), false);
    });
    app.wait_until("the review of the certificate", |state| {
        matches!(
            state.preset_draft().map(|draft| &draft.test),
            Some(ConnectionTest::Untrusted(_))
        )
    });
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app.click("preset-trust");
    wait_for_the_test_to_finish(&mut app);
    app.runtime.update(|state, _| state.close_every_dialog());
    app.settle();

    let job = app.state().uploads.jobs()[0].job;
    app.click("nav-uploads");
    app.click(&format!("job{}-retry", job.0));

    app.wait_until("the retry to fail", move |state| {
        state.uploads.view_of(job).map(|view| view.phase) == Some(UploadPhase::Failed)
    });
    let failure = app.state().uploads.view_of(job).unwrap().failure.clone();
    assert_eq!(
        failure.as_deref(),
        Some("login refused for photographer on 127.0.0.1")
    );
}

fn start_an_sftp_destination(app: &mut Harness, port: u16) {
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
    app.click("preset-protocol-segment2");
}

// Its two extra rows put Save below what one scroll reaches.
fn save_the_longer_key_file_form(app: &mut Harness) {
    scroll_to_the_bottom_of_the_upload_settings(app);
    scroll_to_the_bottom_of_the_upload_settings(app);
    app.click("preset-save");
}

fn kept_passphrase(account: &str) -> Option<String> {
    keychain::passphrase(account)
        .unwrap()
        .map(|passphrase| passphrase.expose().to_owned())
}

#[test]
fn each_sftp_sign_in_shows_only_its_own_fields() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-upload");
    app.click("preset-add");
    let shown = |app: &Harness| {
        ["preset-password", "preset-key-file", "preset-passphrase"].map(|field| app.shows(field))
    };
    assert!(!app.shows("preset-sign-in-segment0"));

    app.click("preset-protocol-segment2");
    assert_eq!(shown(&app), [true, false, false]);
    app.click("preset-sign-in-segment1");
    assert_eq!(shown(&app), [false, true, true]);
    app.click("preset-sign-in-segment2");
    assert_eq!(shown(&app), [false, false, false]);

    app.click("preset-protocol-segment0");
    assert_eq!(shown(&app), [true, false, false]);
    assert!(!app.shows("preset-sign-in-segment0"));
}

#[test]
fn the_ssh_agent_choice_is_saved_and_shown_again() {
    let mut app = synthetic(5);
    start_an_sftp_destination(&mut app, 22022);
    app.click("preset-sign-in-segment2");
    scroll_to_the_bottom_of_the_upload_settings(&mut app);

    app.click("preset-save");
    app.click("preset-edit0");

    assert_eq!(
        app.state().uploads_ui.presets().presets[0].auth,
        AuthMethod::SshAgent
    );
    assert_eq!(
        app.state().preset_draft().unwrap().sign_in(),
        SignInChoice::SshAgent
    );
}

#[test]
fn a_key_file_passphrase_is_kept_in_the_keychain_and_in_no_file() {
    let mut app = synthetic(5);
    start_an_sftp_destination(&mut app, 22022);
    app.click("preset-sign-in-segment1");
    app.click("preset-key-file");
    app.type_text("/keys/agency");
    app.click("preset-passphrase");
    app.type_text("open sesame");
    save_the_longer_key_file_form(&mut app);
    let id = app.state().uploads_ui.presets().presets[0].id.clone();

    assert_eq!(kept_passphrase(&id).as_deref(), Some("open sesame"));
    assert!(keychain::password(&id).is_err());
    assert_eq!(app.saved_state().destinations[0].0.id, id);
    for file in ["state.sqlite", "state.sqlite-wal"] {
        let written = std::fs::read(app.config_file(file)).unwrap_or_default();
        let written = String::from_utf8_lossy(&written);
        assert!(!written.contains("open sesame"), "{file}");
    }
    let closed_draft = &app.state().overlay.settings_window().unwrap().upload.draft;
    assert_eq!(closed_draft.passphrase.text, "");

    app.click("preset-edit0");
    app.click("preset-name");
    app.type_text("2");
    save_the_longer_key_file_form(&mut app);
    assert_eq!(kept_passphrase(&id).as_deref(), Some("open sesame"));

    app.click("preset-remove0");
    assert_eq!(kept_passphrase(&id), None);
}

#[test]
fn testing_a_key_file_uses_the_typed_passphrase() {
    let server = HostKeyOnlySshServer::spawn();
    let folder = tempfile::tempdir().unwrap();
    let key_path = folder.path().join("id_agency");
    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
        .unwrap()
        .encrypt(&mut rand::rng(), "open sesame")
        .unwrap();
    let text = key.to_openssh(russh::keys::ssh_key::LineEnding::LF);
    std::fs::write(&key_path, text.unwrap().as_str()).unwrap();
    let mut app = synthetic(5);
    start_an_sftp_destination(&mut app, server.port);
    app.click("preset-sign-in-segment1");
    app.click("preset-key-file");
    app.type_text(key_path.to_str().unwrap());
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app.click("preset-test");
    wait_for_the_test_to_finish(&mut app);
    scroll_to_the_bottom_of_the_upload_settings(&mut app);
    app.click("preset-trust");
    wait_for_the_test_to_finish(&mut app);

    let mut summaries = Vec::new();
    for typed in ["", "open barley", "open sesame"] {
        app.runtime.update(|state, _| {
            state.preset_draft_mut().unwrap().passphrase = rune::TextEdit::new(typed);
            state.test_preset_connection();
        });
        wait_for_the_test_to_finish(&mut app);
        let ConnectionTest::Failed(problem) = test_result(&app) else {
            panic!("the server refuses every key: {:?}", test_result(&app));
        };
        summaries.push(problem.summary);
    }

    assert_eq!(
        summaries,
        ["Passphrase needed", "Wrong passphrase", "Login refused"]
    );
}

#[test]
fn a_waiting_upload_never_signs_in_to_the_old_server_once_its_destination_names_another() {
    let photos = tempfile::tempdir().unwrap();
    let photo = photos.path().join("a.jpg");
    std::fs::write(&photo, "a picture").unwrap();
    let address = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut app = synthetic(5);
    fill_destination_form(&mut app, address.port(), PASSWORD);
    app.click("preset-save");
    let job = enqueue_to_the_saved_preset(&mut app, &photo);
    app.wait_until("the job waits", move |state| {
        phase_of(state, job) == Some(UploadPhase::Waiting)
    });

    app.click("preset-edit0");
    app.runtime.update(|state, _| {
        let draft = state.preset_draft_mut().unwrap();
        draft.host = rune::TextEdit::new("elsewhere.invalid");
        draft.password = rune::TextEdit::new("the new password");
        state.save_preset_draft();
    });
    let old_root = tempfile::tempdir().unwrap();
    let old_server =
        ScriptedFtpServer::spawn_on(address, old_root.path(), ServerBehavior::default());
    app.wait_until("the job ends", move |state| {
        matches!(
            phase_of(state, job),
            Some(UploadPhase::Failed | UploadPhase::Succeeded)
        )
    });

    assert_eq!(
        *old_server.passwords_offered.lock().unwrap(),
        Vec::<String>::new()
    );
    let view = app.state().uploads.view_of(job).unwrap();
    assert_eq!(
        view.failure.as_deref(),
        Some("agency now points at another server")
    );
}

fn enqueue_to_the_saved_preset(app: &mut Harness, photo: &Path) -> JobId {
    let mut enqueued = None;
    app.runtime.update(|state, _| {
        let destination = state.uploads_ui.presets().presets[0].resolve().unwrap();
        let job = UploadJob {
            local_path: photo.to_owned(),
            destination,
            remote_file_name: Some("a.jpg".into()),
            if_exists: IfExists::Replace,
        };
        enqueued = Some(state.uploads.enqueue(QueuedUpload::an_untouched_file(
            photo.to_owned(),
            job,
            "a.jpg",
            "agency",
        )));
    });
    app.settle();
    enqueued.unwrap()
}

fn phase_of(state: &State, job: JobId) -> Option<UploadPhase> {
    state.uploads.view_of(job).map(|view| view.phase)
}

const OLD_PRESETS: &str = r#"
    [[preset]]
    id = "agency-id"
    name = "agency"
    protocol = "ftp"
    host = "ftp.agency.example"
    user = "photographer"

    [[preset]]
    id = "wire-id"
    name = "wire"
    protocol = "ftp"
    host = "ftp.wire.example"
    user = "photographer"
"#;

#[test]
fn send_options_follow_destinations_the_tool_imported_and_then_renamed_or_deleted() {
    let config = tempfile::tempdir().unwrap();
    let old_presets = config.path().join("upload-presets.toml");
    std::fs::write(&old_presets, OLD_PRESETS).unwrap();
    std::fs::write(
        config.path().join("settings.toml"),
        "[uploads.options.agency]\nnext_sequence = 7\n[uploads.options.wire]\nnext_sequence = 9\n",
    )
    .unwrap();
    let tool_database = config.path().join("state.sqlite");
    let opened = photorig_state::open_or_start_over(&tool_database);
    let mut tool = opened.unwrap().database;
    tool.import_destinations(Some(&old_presets)).unwrap();
    let added_again = DestinationPreset {
        id: "another-wire-id".into(),
        ..tool.destinations().unwrap()[1].preset.clone()
    };
    tool.write::<photorig_state::StateError>(|writing| {
        writing.change_destination("agency-id", |preset| preset.name = "desk".into())?;
        writing.remove_destination("wire-id")?;
        writing.save_destination(&added_again, None)
    })
    .unwrap();
    drop(tool);

    let app = restart(synthetic_with_config(5, config));

    let saved: Vec<(String, u32)> = (app.saved_state().destinations.into_iter())
        .map(|(preset, options)| (preset.name, options.next_sequence))
        .collect();
    let unused = SendOptions::default().next_sequence;
    assert_eq!(saved, [("desk".into(), 7), ("wire".into(), unused)]);
    let used = app.state().uploads_ui.send_options_for(Some("desk"));
    assert_eq!(used.next_sequence, 7);
}

#[test]
fn saving_an_edit_of_a_destination_another_program_removed_does_not_bring_it_back() {
    let mut app = app_editing_a_pinned_ftps_destination();
    app.database()
        .write::<photorig_state::StateError>(|writing| writing.remove_destination("agency-id"))
        .unwrap();

    app.runtime.update(|state, _| state.save_preset_draft());
    app.settle();

    assert!(app.saved_state().destinations.is_empty());
    assert!(app.shows_text("Upload destinations not saved"));
    assert!(app.state().preset_draft().is_some());
}
