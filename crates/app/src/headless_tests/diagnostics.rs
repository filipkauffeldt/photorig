use chrono::Local;
use photorig_transfer::keychain;

use super::metadata::captioned_folder;
use super::*;
use crate::build_info;
use crate::crash_log::write_crash_log_for_tests;
use crate::problem::Problem;

const CRASH_NOTICE: &str = "PhotoRig quit unexpectedly last time.";

fn clipboard(app: &Harness) -> String {
    app.runtime
        .copy_request
        .as_deref()
        .expect("something was copied")
        .to_owned()
}

fn open_general_settings(app: &mut Harness) {
    app.command_key(',');
    app.click("tab-general");
}

fn copy_diagnostics_from_settings(app: &mut Harness) -> String {
    open_general_settings(app);
    app.click("copy-diagnostics");
    clipboard(app)
}

fn config_with_a_crash(message: &str) -> tempfile::TempDir {
    let config = tempfile::tempdir().unwrap();
    write_crash_log_for_tests(&config.path().join("crashes"), message, Local::now());
    config
}

#[test]
fn general_settings_end_with_the_version_and_the_commit_in_mono() {
    let mut app = synthetic(5);

    open_general_settings(&mut app);

    assert!(app.shows_text("Version"));
    assert!(app.shows_text(&build_info::version_with_commit()));
    assert!(app.shows_text("Diagnostics"));
    assert!(app.shows("copy-diagnostics"));
}

#[test]
fn copy_diagnostics_copies_the_system_the_session_and_confirms() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ]);
    let mut app = open(&folder);

    let copied = copy_diagnostics_from_settings(&mut app);
    let opened_folder = photorig_core::path::canonicalize(folder.path()).unwrap();

    for expected in [
        format!("PhotoRig {} ({})", build_info::VERSION, build_info::COMMIT),
        "OS: ".to_owned(),
        format!("Architecture: {}", std::env::consts::ARCH),
        "Window: 1440 x 900 at scale 1".to_owned(),
        format!("Open folder: {} (2 photos)", opened_folder.display()),
        "Folders in the list: 1".to_owned(),
        "Running ingests: 0".to_owned(),
        "Running uploads: 0".to_owned(),
        "Recent problems: none".to_owned(),
        "Last crash: none".to_owned(),
    ] {
        assert!(
            copied.contains(&expected),
            "{expected:?} missing from\n{copied}"
        );
    }
    assert!(app.shows_text("Copied diagnostics"));
}

#[test]
fn copy_diagnostics_lists_the_last_twenty_problems_of_the_session() {
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        for number in 0..25 {
            state.notices.show_failure(Problem::new(
                format!("Problem number {number:02}"),
                format!("details {number:02}"),
            ));
        }
    });

    let copied = copy_diagnostics_from_settings(&mut app);

    assert!(
        copied.contains("- Problem number 24: details 24"),
        "{copied}"
    );
    assert!(copied.contains("- Problem number 05: details 05"));
    assert!(!copied.contains("Problem number 04"));
    assert!(!copied.contains("Problem number 00"));
}

#[test]
fn copy_diagnostics_ends_with_the_newest_crash_log_in_full() {
    let config = config_with_a_crash("the album could not be opened");
    let mut app = synthetic_with_config(5, config);

    let copied = copy_diagnostics_from_settings(&mut app);

    assert!(copied.contains("Last crash\nPhotoRig crash log"));
    assert!(copied.contains("Message: the album could not be opened"));
    assert!(copied.contains("Backtrace:"));
}

#[test]
fn copy_diagnostics_never_holds_a_password_user_name_or_caption() {
    let folder = captioned_folder(&[("a.jpg", "Private caption about the family")]);
    let mut app = open(&folder);
    keychain::store_password("agency-id", "s3cret-pass").unwrap();
    app.runtime.update(|state, _| {
        let mut preset = super::upload::ftp_preset("agency", "127.0.0.1", Some(1), false, false);
        preset.user = "photographer-7".into();
        state.uploads_ui.stage_presets(vec![preset]);
        state.notices.show_failure(Problem::new(
            "Upload failed",
            "a.jpg: photographer-7 was refused by 127.0.0.1",
        ));
    });

    let copied = copy_diagnostics_from_settings(&mut app);

    assert!(copied.contains("Upload failed"));
    assert!(copied.contains("[removed] was refused by 127.0.0.1"));
    for secret in ["s3cret-pass", "photographer-7", "Private caption"] {
        assert!(!copied.contains(secret), "{secret:?} leaked into\n{copied}");
    }
}

#[test]
fn a_crash_from_the_last_run_shows_a_toast_once_with_a_copy_diagnostics_action() {
    let config = config_with_a_crash("the album could not be opened");

    let mut app = synthetic_with_config(5, config);

    assert!(app.shows_text(CRASH_NOTICE));
    assert!(app.shows_text("Copy diagnostics"));
    app.click_text("Copy diagnostics");
    assert!(clipboard(&app).contains("Message: the album could not be opened"));
    assert!(app.shows_text("Copied diagnostics"));

    let reopened = restart(app);

    assert!(!reopened.shows_text(CRASH_NOTICE));
}

#[test]
fn a_run_after_a_clean_exit_shows_no_crash_toast() {
    let app = synthetic(5);

    assert!(!app.shows_text(CRASH_NOTICE));
}

#[test]
fn a_newer_crash_is_announced_again_after_the_earlier_one_was() {
    let config = config_with_a_crash("first");
    let app = synthetic_with_config(5, config);
    let crashes = app.config.path().join("crashes");
    assert!(app.shows_text(CRASH_NOTICE));
    write_crash_log_for_tests(
        &crashes,
        "second",
        Local::now() + chrono::Duration::minutes(5),
    );

    let reopened = restart(app);

    assert!(reopened.shows_text(CRASH_NOTICE));
    assert!(!restart(reopened).shows_text(CRASH_NOTICE));
}
