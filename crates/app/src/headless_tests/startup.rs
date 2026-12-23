use super::*;
use crate::action_names::NAMED_ACTIONS;

const TWO_PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
];

fn start_remembering(recent_folders: &[&std::path::Path]) -> Harness {
    let config = tempfile::tempdir().unwrap();
    let mut settings = crate::settings::Settings::default();
    for folder in recent_folders {
        settings.remember_folder(folder.to_path_buf());
    }
    std::fs::write(
        config.path().join("settings.toml"),
        settings.to_toml().unwrap(),
    )
    .unwrap();
    launch_with_config(Options::default(), config)
}

fn assert_shows_an_empty_library(app: &Harness) {
    assert_eq!(app.state().photos.image_count(), 0);
    assert!(app.state().library_is_empty());
    assert!(app.shows("open-folder-empty"));
    assert!(app.state().current_fields().is_none());
    for sample_text in ["Match day", "Jane Doe", "NIKON", "_DSC"] {
        assert!(!app.shows_text_containing(sample_text), "{sample_text}");
    }
}

impl Harness {
    fn shows_text_containing(&self, part: &str) -> bool {
        self.runtime
            .elements()
            .iter()
            .any(|element| (element.text.as_deref()).is_some_and(|text| text.contains(part)))
    }
}

#[test]
fn a_first_start_shows_an_empty_library_without_sample_content() {
    let app = launch(Options::default());

    assert_shows_an_empty_library(&app);
    assert!(app.state().folder_list.rows().is_empty());
    assert!(!app.state().photos.shows_sample_content());
}

#[test]
fn a_start_reopens_the_folder_opened_last_not_the_one_listed_first() {
    let first = photo_folder(TWO_PHOTOS);
    let second = photo_folder(&TWO_PHOTOS[..1]);
    let mut app = open(&first);
    app.runtime.update(|state, transaction| {
        state.open_folder(second.path(), transaction);
        state.open_folder(first.path(), transaction);
    });
    app.settle();

    let reopened = restart(app);

    assert_eq!(
        reopened.state().folder.path,
        Some(crate::state::canonical(first.path()))
    );
    assert_eq!(reopened.visible_names(), ["a.jpg", "b.jpg"]);
    assert_eq!(reopened.selected(), [0]);
    assert!(!reopened.shows("open-folder-empty"));
}

#[test]
fn a_start_with_only_a_recent_list_reopens_its_newest_folder() {
    let folder = photo_folder(TWO_PHOTOS);
    let config = tempfile::tempdir().unwrap();
    let settings = format!("recent_folders = [{:?}]\n", folder.path());
    std::fs::write(config.path().join("settings.toml"), settings).unwrap();

    let app = launch_with_config(Options::default(), config);

    assert_eq!(app.visible_names(), ["a.jpg", "b.jpg"]);
}

#[test]
fn a_start_whose_last_folder_is_gone_opens_the_one_still_there_and_keeps_both_listed() {
    let kept = photo_folder(TWO_PHOTOS);
    let gone = photo_folder(TWO_PHOTOS);
    let gone_path = gone.path().to_owned();
    drop(gone);

    let app = start_remembering(&[kept.path(), &gone_path]);

    assert_eq!(
        app.state().folder.path,
        Some(crate::state::canonical(kept.path()))
    );
    assert!(app.state().notices.toast().is_none());
    assert_eq!(app.state().folder_list.rows().len(), 2);
}

#[test]
fn a_start_whose_only_folder_is_gone_shows_an_empty_library() {
    let gone = photo_folder(TWO_PHOTOS);
    let gone_path = gone.path().to_owned();
    drop(gone);

    let app = start_remembering(&[&gone_path]);

    assert_shows_an_empty_library(&app);
    assert!(app.state().notices.toast().is_none());
}

#[test]
fn closing_every_folder_leaves_the_next_start_empty() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = open(&folder);
    app.command_key('w');

    let restarted = restart(app);

    assert_shows_an_empty_library(&restarted);
}

#[test]
fn every_action_is_harmless_with_no_folder_open() {
    for &(action, name) in NAMED_ACTIONS {
        let mut app = launch(Options::default());

        app.runtime.update(|state, transaction| {
            state.apply(action, transaction);
        });
        app.settle();

        assert_eq!(app.state().photos.image_count(), 0, "{name}");
    }
}

#[test]
fn the_sidebar_opens_ingest_and_settings_with_no_folder_open() {
    let mut app = launch(Options::default());

    app.click("nav-ingest");
    assert!(matches!(
        app.state().overlay.top,
        crate::state::Overlay::Ingest
    ));
    app.press(Key::Escape);
    app.click("nav-settings");

    assert!(matches!(
        app.state().overlay.top,
        crate::state::Overlay::Settings(_)
    ));
}
