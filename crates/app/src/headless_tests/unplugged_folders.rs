use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rune::Mods;

use super::*;
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::state::{REACH_CHECKS, canonical};

const UNPLUGGED: &str = "unplugged";

struct Drive {
    root: TempDir,
}

impl Drive {
    fn with_folders(folders: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for (name, letters) in folders {
            let folder = root.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            for (position, letter) in letters.chars().enumerate() {
                let taken = format!("2026:12:01 10:00:{position:02}");
                std::fs::write(
                    folder.join(format!("{letter}.jpg")),
                    jpeg_taken_with("NIKON Z 6", &taken, 1),
                )
                .unwrap();
            }
        }
        Self { root }
    }

    fn folder(&self, name: &str) -> PathBuf {
        canonical(self.root.path()).join(name)
    }

    fn unplug(&self, name: &str) {
        rename_once_released(&self.folder(name), &self.set_aside(name));
    }

    fn plug_in(&self, name: &str) {
        rename_once_released(&self.set_aside(name), &self.folder(name));
    }

    fn set_aside(&self, name: &str) -> PathBuf {
        self.root.path().join(format!("{name}.{UNPLUGGED}"))
    }
}

// Windows refuses to rename a folder while a background reader still has one of its files open.
pub(super) fn rename_once_released(from: &Path, to: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Err(refusal) = std::fs::rename(from, to) {
        assert!(Instant::now() < deadline, "{}: {refusal}", from.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Harness {
    fn open_folder_at(&mut self, folder: &Path) {
        self.runtime.update(|state, transaction| {
            state.open_folder(folder, transaction);
        });
        self.wait_until_shown();
    }

    fn wait_until_shown(&mut self) {
        self.wait_for_the_capture_facts();
        self.wait_until("the restored view", |state| {
            !state.browsing.is_waiting_to_restore_a_view()
        });
    }

    fn listed_row_of(&self, folder: &Path) -> usize {
        (self.state().folder_list.rows().iter())
            .position(|row| row.path == folder)
            .unwrap_or_else(|| panic!("{} is not listed", folder.display()))
    }

    fn row_is_missing(&self, folder: &Path) -> bool {
        self.state().folder_list.rows()[self.listed_row_of(folder)].is_out_of_reach()
    }

    fn click_row_of(&mut self, folder: &Path, mods: Mods) {
        let row = self.listed_row_of(folder);
        self.click_holding(&format!("folder{row}"), mods);
        self.settle();
    }

    fn shown_folder(&self) -> Option<PathBuf> {
        self.state().folder.path.clone()
    }

    fn put_cursor_on_photo(&mut self, name: &str) {
        let index = (0..self.state().photos.image_count())
            .find(|&index| self.state().photos.image_name(index) == name)
            .unwrap_or_else(|| panic!("no photo {name}"));
        self.click(&format!("c{index}"));
    }

    fn name_of_cursor(&self) -> String {
        self.state()
            .photos
            .image_name(self.state().browsing.cursor())
    }

    fn quit_and_start_again(mut self) -> Harness {
        self.runtime.update(|state, _| state.save_before_closing());
        let Harness { runtime, config } = self;
        drop(runtime);
        launch_with_config(Options::default(), config)
    }

    fn notice_drive_changes(&mut self) {
        self.runtime.update(|state, transaction| {
            state.check_the_listed_folders(transaction);
        });
        self.settle();
    }
}

fn the_shoots() -> (Drive, Harness) {
    let drive = Drive::with_folders(&[("aik", "abcde"), ("hammarby", "uvw"), ("mjallby", "xy")]);
    let mut app = open_at(&drive.folder("mjallby"));
    app.open_folder_at(&drive.folder("hammarby"));
    app.open_folder_at(&drive.folder("aik"));
    (drive, app)
}

fn open_at(folder: &Path) -> Harness {
    let mut harness = launch(Options {
        folder: Some(folder.to_owned()),
        ..Options::default()
    });
    harness.wait_until_shown();
    harness
}

#[test]
fn a_folder_on_an_unplugged_drive_stays_listed_dimmed_and_without_a_count() {
    let (drive, app) = the_shoots();
    drive.unplug("hammarby");

    let mut app = app.quit_and_start_again();
    app.wait_until_shown();

    let hammarby = drive.folder("hammarby");
    let row = app.listed_row_of(&hammarby);
    assert_eq!(app.state().folder_list.rows().len(), 3);
    assert!(app.row_is_missing(&hammarby));
    assert!(app.shows(&format!("folder{row}")));
    assert!(!app.shows(&format!("folder{row}-count")));
    assert!(!app.row_is_missing(&drive.folder("aik")));
}

#[test]
fn the_all_row_counts_the_photos_still_connected_while_a_folder_is_missing() {
    let (drive, app) = the_shoots();
    drive.unplug("hammarby");

    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    app.wait_until("every count", |state| {
        state.photo_count_of_every_folder() == Some(7)
    });

    assert!(app.shows("folder-all-count"));
}

#[cfg(unix)]
struct UnreadableFolder(PathBuf);

#[cfg(unix)]
impl UnreadableFolder {
    fn make(folder: PathBuf) -> Self {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
        Self(folder)
    }
}

#[cfg(unix)]
impl Drop for UnreadableFolder {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_dimmed_without_a_count_and_says_so_when_clicked() {
    let (drive, mut app) = the_shoots();
    let hammarby = drive.folder("hammarby");
    let _unreadable = UnreadableFolder::make(hammarby.clone());

    app.notice_drive_changes();

    let row = app.listed_row_of(&hammarby);
    assert!(app.row_is_missing(&hammarby));
    assert!(!app.shows(&format!("folder{row}-count")));
    let shown = app.shown_folder();
    app.click_row_of(&hammarby, Mods::default());
    assert!(app.shows_text("Can't be read"));
    assert!(!app.shows_text("Not connected"));
    assert_eq!(app.shown_folder(), shown);
}

#[test]
fn clicking_a_missing_folder_says_it_is_not_connected_and_changes_nothing() {
    let (drive, app) = the_shoots();
    drive.unplug("hammarby");
    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    let shown = app.shown_folder();

    app.click_row_of(&drive.folder("hammarby"), Mods::default());

    assert!(app.shows_text("Not connected"));
    assert_eq!(app.shown_folder(), shown);
}

#[test]
fn a_start_whose_last_folder_is_missing_opens_the_most_recent_available_one() {
    let (drive, app) = the_shoots();
    drive.unplug("aik");

    let mut app = app.quit_and_start_again();
    app.wait_until_shown();

    assert_eq!(app.shown_folder(), Some(drive.folder("hammarby")));
    assert_eq!(app.visible_names(), ["u.jpg", "v.jpg", "w.jpg"]);
    assert!(app.row_is_missing(&drive.folder("aik")));
}

#[test]
fn a_start_with_every_folder_missing_shows_the_empty_library() {
    let (drive, app) = the_shoots();
    for name in ["aik", "hammarby", "mjallby"] {
        drive.unplug(name);
    }

    let app = app.quit_and_start_again();

    assert!(app.state().library_is_empty());
    assert!(app.shows("open-folder-empty"));
    assert_eq!(app.state().folder_list.rows().len(), 3);
}

#[test]
fn plugging_the_drive_back_in_brings_the_row_back_and_switches_to_its_saved_place() {
    let (drive, mut app) = the_shoots();
    app.put_cursor_on_photo("d.jpg");
    drive.unplug("aik");
    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    assert_eq!(app.shown_folder(), Some(drive.folder("hammarby")));

    drive.plug_in("aik");
    let aik = drive.folder("aik");
    app.wait_until("aik is back", |state| {
        state.folder.path.as_deref() == Some(aik.as_path())
    });
    app.wait_until_shown();

    assert!(!app.row_is_missing(&aik));
    assert!(app.shows(&format!("folder{}-count", app.listed_row_of(&aik))));
    assert_eq!(app.name_of_cursor(), "d.jpg");
}

#[test]
fn plugging_the_drive_back_in_after_switching_folders_does_not_switch() {
    let (drive, app) = the_shoots();
    drive.unplug("aik");
    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    app.click_row_of(&drive.folder("mjallby"), Mods::default());
    app.wait_until_shown();

    drive.plug_in("aik");
    let aik = drive.folder("aik");
    app.wait_until("aik is back", |state| {
        (state.folder_list.rows().iter()).any(|row| row.path == aik && !row.is_out_of_reach())
    });

    assert_eq!(app.shown_folder(), Some(drive.folder("mjallby")));
}

#[test]
fn ctrl_and_shift_clicks_skip_a_missing_folder() {
    let (drive, app) = the_shoots();
    drive.unplug("hammarby");
    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    let control = Mods {
        cmd: true,
        ctrl: !cfg!(target_os = "macos"),
        logo: cfg!(target_os = "macos"),
        ..Mods::default()
    };

    app.click_row_of(&drive.folder("aik"), Mods::default());
    app.wait_until_shown();
    app.click_row_of(&drive.folder("hammarby"), control);
    assert_eq!(app.shown_folder(), Some(drive.folder("aik")));
    app.click_row_of(&drive.folder("mjallby"), shift());
    app.wait_until_shown();

    let shown = FolderSet::of([drive.folder("aik"), drive.folder("mjallby")]);
    assert_eq!(
        app.state().folder.viewed(),
        Some(ViewedFolders::These(shown))
    );
}

#[test]
fn a_missing_folder_leaves_all_and_its_count_and_rejoins_when_it_returns() {
    let (drive, mut app) = the_shoots();
    app.click("folder-all");
    app.wait_until_shown();
    assert_eq!(app.state().photos.photo_count(), 10);
    drive.unplug("aik");

    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    assert!(app.state().folder.shows_all);
    assert_eq!(app.state().photos.photo_count(), 5);
    assert_eq!(app.state().photo_count_of_every_folder(), Some(5));

    drive.plug_in("aik");
    app.wait_until("aik rejoins All", |state| state.photos.photo_count() == 10);
    assert!(app.state().folder.shows_all);
    assert_eq!(app.state().photo_count_of_every_folder(), Some(10));
}

#[test]
fn a_missing_folder_leaves_a_set_and_rejoins_it_when_it_returns() {
    let (drive, mut app) = the_shoots();
    app.click_row_of(
        &drive.folder("hammarby"),
        Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            ..Mods::default()
        },
    );
    app.wait_until_shown();
    let set = app.state().folder.viewed();
    drive.unplug("aik");

    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    assert_eq!(app.state().folder.viewed(), set);
    assert_eq!(app.visible_names(), ["u.jpg", "v.jpg", "w.jpg"]);

    drive.plug_in("aik");
    app.wait_until("aik rejoins the set", |state| {
        state.photos.photo_count() == 8
    });
    assert_eq!(app.state().folder.viewed(), set);
}

#[test]
fn a_folder_unplugged_while_open_dims_and_the_view_falls_back_without_switching_back() {
    let (drive, mut app) = the_shoots();
    let aik = drive.folder("aik");

    drive.unplug("aik");
    app.notice_drive_changes();
    app.wait_until_shown();

    assert!(app.row_is_missing(&aik));
    assert_eq!(app.shown_folder(), Some(drive.folder("hammarby")));
    drive.plug_in("aik");
    app.wait_until("aik is back", |state| {
        (state.folder_list.rows().iter()).any(|row| row.path == aik && !row.is_out_of_reach())
    });
    assert_eq!(app.shown_folder(), Some(drive.folder("hammarby")));
}

#[test]
fn a_folder_missing_at_one_start_gets_its_saved_place_back_at_the_next_start() {
    let (drive, mut app) = the_shoots();
    app.put_cursor_on_photo("d.jpg");
    drive.unplug("aik");
    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    assert_eq!(app.shown_folder(), Some(drive.folder("hammarby")));

    drive.plug_in("aik");
    let mut app = app.quit_and_start_again();
    app.wait_until_shown();

    assert_eq!(app.shown_folder(), Some(drive.folder("aik")));
    assert_eq!(app.name_of_cursor(), "d.jpg");
}

#[test]
fn a_plain_drive_unplugged_while_its_folder_is_open_is_noticed_without_a_refresh_or_a_photo_load() {
    let (drive, mut app) = the_shoots();
    app.wait_until("every thumbnail", |state| {
        state.loader.thumbnails_outstanding() == 0
    });
    let aik = drive.folder("aik");
    let checks_before = app.state().folder_list.folder_presence_checks();
    let refreshes_before = app.state().refresh.turns();
    let hammarby = Some(drive.folder("hammarby"));

    drive.unplug("aik");
    app.wait_until("aik dims and gives way to hammarby", |state| {
        (state.folder_list.rows().iter()).any(|row| row.path == aik && row.is_out_of_reach())
            && state.folder.path == hammarby
    });
    app.wait_until_shown();

    assert!(app.state().folder_list.folder_presence_checks() > checks_before);
    assert_eq!(app.state().refresh.turns(), refreshes_before);
}

#[test]
fn nothing_is_checked_with_no_folder_open_and_none_missing() {
    let mut app = launch(Options::default());

    app.runtime.frame(30.0);
    app.settle();

    assert_eq!(app.state().folder_list.folder_presence_checks(), 0);
}

impl Harness {
    // One update, so no listing can arrive between choosing the folder and the check.
    fn open_folder_and_notice_drive_changes(&mut self, folder: &Path) {
        self.runtime.update(|state, transaction| {
            state.open_folder(folder, transaction);
            state.check_the_listed_folders(transaction);
        });
        self.wait_until_listed();
    }

    fn wait_until_listed(&mut self) {
        self.settle();
        self.wait_until_shown();
    }
}

#[test]
fn a_folder_being_opened_still_opens_when_the_shown_one_is_unplugged() {
    let (drive, mut app) = the_shoots();
    drive.unplug("aik");

    app.open_folder_and_notice_drive_changes(&drive.folder("mjallby"));

    assert_eq!(app.shown_folder(), Some(drive.folder("mjallby")));
}

#[test]
fn a_folder_being_opened_still_opens_when_one_of_several_shown_is_unplugged() {
    let (drive, mut app) = the_shoots();
    app.click_row_of(&drive.folder("hammarby"), command());
    app.wait_until_listed();
    drive.unplug("hammarby");

    app.open_folder_and_notice_drive_changes(&drive.folder("mjallby"));

    assert_eq!(app.shown_folder(), Some(drive.folder("mjallby")));
}

#[test]
fn a_folder_being_opened_that_is_unplugged_too_leaves_the_most_recent_available_one() {
    let (drive, mut app) = the_shoots();
    drive.unplug("aik");
    drive.unplug("mjallby");

    app.open_folder_and_notice_drive_changes(&drive.folder("mjallby"));

    assert_eq!(app.shown_folder(), Some(drive.folder("hammarby")));
}

#[test]
fn a_folder_that_fails_to_open_is_dimmed_without_checking_the_disk() {
    let (drive, mut app) = the_shoots();
    drive.unplug("aik");
    drive.unplug("hammarby");
    let chosen = drive.folder("hammarby");

    app.runtime.update(|state, transaction| {
        state.open_folder(&chosen, transaction);
        let checks = REACH_CHECKS.get();
        state.finish_listing_folders(transaction);
        assert_eq!(REACH_CHECKS.get(), checks);
        let rows = state.folder_list.rows();
        assert!(
            rows.iter()
                .any(|row| row.path == chosen && row.is_out_of_reach())
        );
    });

    let fallback = Some(drive.folder("mjallby"));
    app.wait_until(
        "the periodic check to leave the unplugged folder",
        |state| state.folder.path == fallback,
    );
}

#[test]
fn closing_the_folder_being_opened_leaves_an_unplugged_shown_one() {
    let (drive, mut app) = the_shoots();
    drive.unplug("aik");
    let chosen = drive.folder("mjallby");

    app.runtime.update(|state, transaction| {
        state.open_folder(&chosen, transaction);
        state.check_the_listed_folders(transaction);
        let checks = REACH_CHECKS.get();
        state.close_folder(&chosen, transaction);
        assert_eq!(REACH_CHECKS.get(), checks);
    });
    app.wait_until_listed();

    assert_eq!(app.shown_folder(), Some(drive.folder("hammarby")));
}

#[test]
fn plugging_the_drive_back_in_after_choosing_a_folder_in_the_dialog_does_not_switch() {
    let (drive, app) = the_shoots();
    drive.unplug("aik");
    let mut app = app.quit_and_start_again();
    app.wait_until_shown();
    app.command_key('o');
    app.answer_folder_dialog(Some(&drive.folder("mjallby")), false);
    app.wait_until_listed();

    drive.plug_in("aik");
    app.notice_drive_changes();
    app.wait_until_listed();

    assert_eq!(app.shown_folder(), Some(drive.folder("mjallby")));
}
