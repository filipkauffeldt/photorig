use rune::CloseResponse;

use super::*;
use crate::settings::ThumbnailsPerRow;

const DAMAGED_CONTENTS: [&[u8]; 2] = [b"not = [valid toml", &[0xff, 0xfe, 0x00, 0x80]];

fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

fn toast_detail(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .and_then(|toast| toast.detail.clone())
}

#[test]
fn a_damaged_settings_file_is_kept_as_bad_and_saving_works_from_then_on() {
    for contents in DAMAGED_CONTENTS {
        let config = tempfile::tempdir().unwrap();
        std::fs::write(config.path().join("settings.toml"), contents).unwrap();

        let mut app = synthetic_with_config(5, config);

        assert!(!app.state().settings.general.auto_advance);
        assert_eq!(
            toast_message(&app).as_deref(),
            Some("settings.toml is invalid")
        );
        assert!(
            toast_detail(&app).is_some_and(|detail| detail.contains("settings.toml.bad")),
            "{:?}",
            toast_detail(&app)
        );
        assert!(!app.config_file("settings.toml").exists());
        assert_eq!(
            std::fs::read(app.config_file("settings.toml.bad")).unwrap(),
            contents
        );

        app.runtime.update(|state, _| state.toggle_auto_advance());
        app.runtime.update(|state, _| state.save_before_closing());

        let saved = std::fs::read_to_string(app.config_file("settings.toml")).unwrap();
        assert!(saved.contains("auto_advance = true"), "{saved}");
    }
}

#[test]
fn an_earlier_bad_settings_file_is_not_overwritten_by_a_different_one() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(config.path().join("settings.toml.bad"), "earlier damage").unwrap();
    std::fs::write(config.path().join("settings.toml"), DAMAGED_CONTENTS[0]).unwrap();

    let app = synthetic_with_config(5, config);

    assert_eq!(
        std::fs::read_to_string(app.config_file("settings.toml.bad")).unwrap(),
        "earlier damage"
    );
    assert!(!app.config_file("settings.toml").exists());
    assert_eq!(
        std::fs::read(app.config_file("settings.toml.bad.1")).unwrap(),
        DAMAGED_CONTENTS[0]
    );
}

#[test]
fn an_unreadable_settings_file_is_left_in_place_and_changes_are_reported_not_saved() {
    let config = tempfile::tempdir().unwrap();
    std::fs::create_dir(config.path().join("settings.toml")).unwrap();

    let mut app = synthetic_with_config(5, config);

    assert_eq!(
        toast_message(&app).as_deref(),
        Some("settings.toml could not be read")
    );
    assert!(
        toast_detail(&app).is_some_and(|detail| detail.contains("Changes will not be saved")),
        "{:?}",
        toast_detail(&app)
    );
    assert!(app.config_file("settings.toml").is_dir());
    assert!(!app.config_file("settings.toml.bad").exists());

    app.runtime.update(|state, _| state.toggle_auto_advance());
    app.wait_until("the failed settings save to be reported", |state| {
        state
            .notices
            .toast()
            .is_some_and(|toast| toast.message == "Settings not saved")
    });

    assert!(app.config_file("settings.toml").is_dir());
    assert!(!app.config_file("settings.toml.bad").exists());
}

#[test]
fn closing_right_after_a_change_has_the_newest_settings_on_disk() {
    let mut app = synthetic(5);
    for per_row in [4.0, 3.0, 2.0] {
        app.runtime.update(|state, transaction| {
            state.resize_thumbnails(ThumbnailsPerRow::new(per_row), None, transaction);
        });
    }

    assert_eq!(app.runtime.request_close(), CloseResponse::Close);

    let saved = std::fs::read_to_string(app.config_file("settings.toml")).unwrap();
    assert!(saved.contains("thumbnails_per_row = 2.0"), "{saved}");
}

#[test]
fn a_failed_settings_write_reaches_the_user() {
    let mut app = synthetic(5);
    std::fs::create_dir(app.config_file("settings.toml")).unwrap();

    app.runtime.update(|state, _| state.toggle_auto_advance());
    app.wait_until("the failed settings write to be reported", |state| {
        state
            .notices
            .toast()
            .is_some_and(|toast| toast.message == "Settings not saved")
    });

    assert!(app.shows_text("Settings not saved"));
    assert!(
        toast_detail(&app).is_some_and(|detail| detail.contains("settings.toml")),
        "{:?}",
        toast_detail(&app)
    );
}
