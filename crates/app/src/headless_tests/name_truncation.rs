use super::*;
use crate::settings::{NameKind, NameTruncation};

const LONG_FILE_NAME: &str = "DIF_ORG_ND_20261129_Degerfors_Orebro_Allsvenskan_2558.jpg";
const LONG_FOLDER_NAME: &str =
    "20261129 Degerfors IF – Örebro SK, Allsvenskan kvalspel retur, Stora Valla, Degerfors";

struct Shoot {
    _parent: TempDir,
    folder: PathBuf,
}

fn long_named_shoot() -> Shoot {
    let parent = tempfile::tempdir().unwrap();
    let folder = parent.path().join(LONG_FOLDER_NAME);
    std::fs::create_dir(&folder).unwrap();
    let photo = jpeg_taken_with("NIKON Z 6", "2026:11:29 15:00:00", 1);
    std::fs::write(folder.join(LONG_FILE_NAME), photo).unwrap();
    Shoot {
        _parent: parent,
        folder,
    }
}

fn opened(shoot: &Shoot) -> Harness {
    let mut app = launch(Options {
        folder: Some(shoot.folder.clone()),
        ..Options::default()
    });
    app.wait_for_the_capture_facts();
    app
}

#[derive(Debug, PartialEq)]
struct KeptEnds {
    start: bool,
    end: bool,
}

const KEEP_START: KeptEnds = KeptEnds {
    start: true,
    end: false,
};
const KEEP_END: KeptEnds = KeptEnds {
    start: false,
    end: true,
};
const KEEP_BOTH_ENDS: KeptEnds = KeptEnds {
    start: true,
    end: true,
};

impl Harness {
    fn kept_ends(&self, key: &str) -> KeptEnds {
        let shown = self.name_element(key);
        let [x, y, _, height] = shown.rect;
        let [text_width, _] = shown.text_size.expect("a name is laid out as text");
        let full_length = self.shown_name(key).len();
        let offset_at = |share: f32| {
            let along = x + shown.inset[0] + text_width * share;
            (self.runtime)
                .text_offset_at(key, along, y + height / 2.0)
                .unwrap_or_else(|| panic!("no text offset in {key:?}"))
        };
        let near = |offset: usize| offset * 4 < full_length;
        KeptEnds {
            start: near(offset_at(0.2)),
            end: near(full_length - offset_at(0.8)),
        }
    }

    fn name_element(&self, key: &str) -> rune::ElementInfo {
        (self.runtime.elements().into_iter())
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"))
    }

    fn shown_name(&self, key: &str) -> String {
        (self.name_element(key).text).unwrap_or_else(|| panic!("no text in {key:?}"))
    }

    fn truncate_names(&mut self, names: NameKind, truncation: NameTruncation) {
        self.runtime
            .update(|state, _| state.truncate_names(names, truncation));
        self.settle();
    }

    pub(super) fn open_display_settings(&mut self) {
        self.command_key(',');
        self.click("tab-display");
    }
}

#[test]
fn file_names_keep_their_end_and_folder_names_their_start_by_default() {
    let shoot = long_named_shoot();
    let app = opened(&shoot);

    assert_eq!(app.kept_ends("name0"), KEEP_END);
    assert_eq!(app.kept_ends("inspector-file-name"), KEEP_END);
    assert_eq!(app.kept_ends("folder0-name"), KEEP_START);
    assert_eq!(app.kept_ends("folder-name"), KEEP_START);
}

#[test]
fn file_names_set_to_start_keep_their_start_in_the_grid_and_inspector() {
    let shoot = long_named_shoot();
    let mut app = opened(&shoot);

    app.truncate_names(NameKind::File, NameTruncation::Start);

    assert_eq!(app.kept_ends("name0"), KEEP_START);
    assert_eq!(app.kept_ends("inspector-file-name"), KEEP_START);
    assert_eq!(app.kept_ends("folder0-name"), KEEP_START);
}

#[test]
fn file_names_set_to_middle_keep_both_ends_in_the_grid_and_inspector() {
    let shoot = long_named_shoot();
    let mut app = opened(&shoot);

    app.truncate_names(NameKind::File, NameTruncation::Middle);

    assert_eq!(app.kept_ends("name0"), KEEP_BOTH_ENDS);
    assert_eq!(app.kept_ends("inspector-file-name"), KEEP_BOTH_ENDS);
}

#[test]
fn folder_names_set_to_end_keep_their_end_in_the_sidebar_and_breadcrumb() {
    let shoot = long_named_shoot();
    let mut app = opened(&shoot);

    app.truncate_names(NameKind::Folder, NameTruncation::End);

    assert_eq!(app.kept_ends("folder0-name"), KEEP_END);
    assert_eq!(app.kept_ends("folder-name"), KEEP_END);
    assert_eq!(app.kept_ends("name0"), KEEP_END);
}

#[test]
fn folder_names_set_to_middle_keep_both_ends_in_the_sidebar_and_breadcrumb() {
    let shoot = long_named_shoot();
    let mut app = opened(&shoot);

    app.truncate_names(NameKind::Folder, NameTruncation::Middle);

    assert_eq!(app.kept_ends("folder0-name"), KEEP_BOTH_ENDS);
    assert_eq!(app.kept_ends("folder-name"), KEEP_BOTH_ENDS);
}

#[test]
fn a_truncation_chosen_in_display_settings_is_saved_and_survives_a_restart() {
    let shoot = long_named_shoot();
    let mut app = opened(&shoot);
    app.open_display_settings();

    app.click("file-name-truncation-trigger");
    app.click("file-name-truncation-middle");
    app.click("folder-name-truncation-trigger");
    app.click("folder-name-truncation-end");

    let saved = app.saved_settings();
    assert!(
        saved.contains("file_name_truncation = \"middle\""),
        "{saved}"
    );
    assert!(
        saved.contains("folder_name_truncation = \"end\""),
        "{saved}"
    );
    let reopened = restart(app);
    assert_eq!(reopened.kept_ends("name0"), KEEP_BOTH_ENDS);
    assert_eq!(reopened.kept_ends("folder0-name"), KEEP_END);
}

#[test]
fn each_file_name_option_shows_the_photo_under_the_cursor_cut_its_way() {
    let shoot = long_named_shoot();
    let mut app = opened(&shoot);
    app.open_display_settings();

    app.click("file-name-truncation-trigger");

    app.assert_samples_of("file-name-truncation", LONG_FILE_NAME);
}

#[test]
fn each_folder_name_option_shows_the_open_folder_cut_its_way() {
    let shoot = long_named_shoot();
    let mut app = opened(&shoot);
    app.open_display_settings();

    app.click("folder-name-truncation-trigger");

    app.assert_samples_of("folder-name-truncation", LONG_FOLDER_NAME);
}

#[test]
fn the_options_cut_made_up_names_when_nothing_is_open() {
    let mut app = launch(Options::default());
    app.open_display_settings();

    app.click("file-name-truncation-trigger");
    app.assert_samples_of("file-name-truncation", "DSC_0001_2026-11-29.NEF");
    app.click("file-name-truncation-trigger");
    app.click("folder-name-truncation-trigger");
    app.assert_samples_of("folder-name-truncation", "2026-11-29 Match day");
}

impl Harness {
    fn assert_samples_of(&self, menu: &str, name: &str) {
        for (option, kept) in [
            ("end", KEEP_END),
            ("start", KEEP_START),
            ("middle", KEEP_BOTH_ENDS),
        ] {
            let sample = format!("{menu}-{option}-sample");
            assert_eq!(self.shown_name(&sample), name, "{sample}");
            assert_eq!(self.kept_ends(&sample), kept, "{sample}");
        }
    }
}

#[test]
fn the_multiple_folders_choice_sits_in_display_settings() {
    let mut app = launch(Options::default());
    app.open_display_settings();

    assert!(app.shows("multiple-folders-trigger"));
    app.click("tab-general");
    assert!(!app.shows("multiple-folders-trigger"));
}
