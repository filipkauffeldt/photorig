use std::path::{Path, PathBuf};

use super::*;

struct Places {
    root: TempDir,
}

impl Places {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let photo = jpeg_taken_with("NIKON Z 6", "2026:12:06 15:00:00", 1);
        for folder in ["shoots/20261206 Derby", "exports/web", "setup/codes"] {
            std::fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        std::fs::write(root.path().join("shoots/20261206 Derby/a.jpg"), &photo).unwrap();
        std::fs::write(root.path().join("exports/web/b.jpg"), &photo).unwrap();
        std::fs::write(root.path().join("setup/codes/codes.txt"), "jd\tJane Doe\n").unwrap();
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.path().join(relative)
    }
}

impl Harness {
    fn dialog_starts_in(&self) -> Option<PathBuf> {
        let (_, options) = self.runtime.file_dialog().expect("a file dialog is open");
        options.directory.clone()
    }

    fn choose_in_dialog(&mut self, chosen: Option<&Path>) {
        self.runtime
            .resolve_file_dialog(chosen.map(Path::to_owned))
            .unwrap();
        self.settle();
    }

    fn open_folder_starts_in(&mut self) -> Option<PathBuf> {
        self.command_key('o');
        let start = self
            .state()
            .folder_opening
            .scripted_dialog_start()
            .map(Path::to_owned);
        self.answer_folder_dialog(None, false);
        start
    }

    fn pick_ingest_destination(&mut self, chosen: &Path) {
        self.command_key('g');
        self.click("destination-browse");
        self.choose_in_dialog(Some(chosen));
        self.press(Key::Escape);
    }

    fn open_metadata_settings(&mut self) {
        self.command_key(',');
        self.click("tab-metadata");
    }
}

#[test]
fn a_folder_picked_for_ingest_is_where_open_folder_starts() {
    let places = Places::new();
    let mut app = synthetic(5);
    assert_eq!(app.open_folder_starts_in(), None);

    app.pick_ingest_destination(&places.path("shoots/20261206 Derby"));

    assert_eq!(app.open_folder_starts_in(), Some(places.path("shoots")));
}

#[test]
fn a_folder_opened_from_open_folder_is_where_the_ingest_destination_starts() {
    let places = Places::new();
    let mut app = synthetic(5);
    app.command_key('o');
    app.answer_folder_dialog(Some(&places.path("exports/web")), false);

    app.command_key('g');
    app.click("destination-browse");

    assert_eq!(app.dialog_starts_in(), Some(places.path("exports")));
}

#[test]
fn code_and_template_files_keep_their_own_place_apart_from_folders() {
    let places = Places::new();
    let mut app = synthetic(5);
    app.pick_ingest_destination(&places.path("exports/web"));
    app.open_metadata_settings();

    app.click("code-file-add");
    assert_eq!(app.dialog_starts_in(), None);
    app.choose_in_dialog(Some(&places.path("setup/codes/codes.txt")));
    app.click("template-browse");
    assert_eq!(app.dialog_starts_in(), Some(places.path("setup/codes")));
    app.choose_in_dialog(None);
    app.click("close-settings");

    assert_eq!(app.open_folder_starts_in(), Some(places.path("exports")));
}

#[test]
fn both_places_survive_a_restart() {
    let places = Places::new();
    let mut app = synthetic(5);
    app.pick_ingest_destination(&places.path("exports/web"));
    app.open_metadata_settings();
    app.click("code-file-add");
    app.choose_in_dialog(Some(&places.path("setup/codes/codes.txt")));

    let mut app = restart(app);
    app.open_metadata_settings();
    app.click("template-browse");

    assert_eq!(app.dialog_starts_in(), Some(places.path("setup/codes")));
    app.choose_in_dialog(None);
    app.click("close-settings");
    assert_eq!(app.open_folder_starts_in(), Some(places.path("exports")));
}

#[test]
fn a_remembered_folder_that_is_gone_is_not_offered() {
    let places = Places::new();
    let mut app = synthetic(5);
    app.pick_ingest_destination(&places.path("shoots/20261206 Derby"));

    std::fs::remove_dir_all(places.path("shoots")).unwrap();

    assert_eq!(app.open_folder_starts_in(), None);
}

#[test]
fn the_fallback_folder_dialog_starts_in_and_remembers_the_folders_place() {
    let places = Places::new();
    let mut app = synthetic(5);
    app.pick_ingest_destination(&places.path("shoots/20261206 Derby"));
    app.command_key('o');
    app.fail_folder_dialog();

    assert_eq!(app.dialog_starts_in(), Some(places.path("shoots")));
    app.choose_in_dialog(Some(&places.path("exports/web")));
    app.command_key('g');
    app.click("destination-browse");

    assert_eq!(app.dialog_starts_in(), Some(places.path("exports")));
}
