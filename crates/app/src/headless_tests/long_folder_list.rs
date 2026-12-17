use super::*;
use crate::settings::Settings;
use crate::state::canonical;
use crate::theme::size;

const SHORT_WINDOW: (f32, f32) = (1440.0, 640.0);
const TINY_WINDOW: (f32, f32) = (1440.0, 300.0);
const ONE_PHOTO: &[(&str, &str, &str)] = &[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")];
const THREE_ROWS: f32 = 3.0 * size::NAV_ROW;

fn photo_folders(count: usize) -> Vec<TempDir> {
    (0..count).map(|_| photo_folder(ONE_PHOTO)).collect()
}

fn listing(folders: &[TempDir], window: (f32, f32)) -> Harness {
    listing_with_last_opened(folders, &folders[0], window)
}

fn listing_with_last_opened(folders: &[TempDir], last: &TempDir, window: (f32, f32)) -> Harness {
    let config = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.recent_folders = (folders.iter())
        .map(|folder| canonical(folder.path()))
        .collect();
    settings.folders_by_recency = vec![canonical(last.path())];
    std::fs::write(
        config.path().join("settings.toml"),
        settings.to_toml().unwrap(),
    )
    .unwrap();
    let mut app = launch_in_a_window(Options::default(), config, window);
    app.wait_for_the_capture_facts();
    app
}

fn bottom_of([_, top, _, height]: [f32; 4]) -> f32 {
    top + height
}

fn top_of([_, top, ..]: [f32; 4]) -> f32 {
    top
}

impl Harness {
    fn open_each(&mut self, folders: &[TempDir]) {
        for folder in folders {
            self.runtime.update(|state, transaction| {
                state.open_folder(folder.path(), transaction);
            });
            self.settle();
        }
    }

    fn every_listed_path(&self) -> Vec<PathBuf> {
        (self.state().folder_list.recent_folders.iter())
            .map(|row| row.path.clone())
            .collect()
    }

    fn sidebar_row_of(&self, folder: &TempDir) -> String {
        let position = (self.state().folder_list.recent_folders.iter())
            .position(|row| row.path == canonical(folder.path()))
            .expect("the folder is listed");
        format!("folder{position}")
    }

    fn rect_of_text(&self, wanted: &str) -> [f32; 4] {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some(wanted))
            .unwrap_or_else(|| panic!("no text {wanted:?}"))
            .rect
    }

    fn turn_the_wheel_over(&mut self, key: &str, travel: f32) {
        let (x, y) = self.position(key);
        self.runtime.pointer_move(x, y);
        self.runtime.wheel(x, y, travel);
        for _ in 0..20 {
            self.settle();
        }
    }

    fn shows_whole_in_the_folder_list(&self, row: &str) -> bool {
        let list = rect_of(self, "folder-list");
        let shown = rect_of(self, row);
        top_of(shown) >= top_of(list) - 0.5 && bottom_of(shown) <= bottom_of(list) + 0.5
    }
}

#[test]
fn thirty_opened_folders_are_all_listed_and_stay_listed_after_a_restart() {
    let folders = photo_folders(30);
    let mut app = open(&folders[0]);

    app.open_each(&folders[1..]);

    let every_folder: Vec<PathBuf> = (folders.iter().rev())
        .map(|folder| canonical(folder.path()))
        .collect();
    assert_eq!(app.every_listed_path(), every_folder);
    let restarted = restart(app);
    assert_eq!(restarted.every_listed_path(), every_folder);
}

#[test]
fn the_folders_section_scrolls_while_cameras_and_settings_stay_in_view() {
    let folders = photo_folders(30);
    let mut app = listing(&folders, SHORT_WINDOW);
    let cameras = app.rect_of_text("Cameras");
    let camera = rect_of(&app, "camera0");
    let settings = rect_of(&app, "nav-settings");

    let list = rect_of(&app, "folder-list");
    assert!(bottom_of(list) <= top_of(cameras));
    assert!(list[3] >= THREE_ROWS);
    assert!(bottom_of(settings) <= SHORT_WINDOW.1);
    assert!(!app.shows_whole_in_the_folder_list("folder29"));

    app.turn_the_wheel_over("folder0", -4000.0);

    assert!(app.shows_whole_in_the_folder_list("folder29"));
    assert_eq!(app.rect_of_text("Cameras"), cameras);
    assert_eq!(rect_of(&app, "camera0"), camera);
    assert_eq!(rect_of(&app, "nav-settings"), settings);
}

#[test]
fn a_short_list_takes_only_the_room_its_rows_need() {
    let folders = photo_folders(2);
    let app = listing(&folders, SHORT_WINDOW);

    let list = rect_of(&app, "folder-list");
    let last_row = rect_of(&app, "folder1");

    assert!(bottom_of(list) - bottom_of(last_row) < size::NAV_ROW);
    assert!(app.shows_whole_in_the_folder_list("folder1"));
}

#[test]
fn the_folders_keep_three_rows_and_the_whole_sidebar_scrolls_when_even_that_does_not_fit() {
    let folders = photo_folders(30);
    let mut app = listing(&folders, TINY_WINDOW);

    assert!(rect_of(&app, "folder-list")[3] >= THREE_ROWS);
    assert!(bottom_of(rect_of(&app, "nav-settings")) > TINY_WINDOW.1);

    app.turn_the_wheel_over("nav-ingest", -4000.0);

    assert!(bottom_of(rect_of(&app, "nav-settings")) <= TINY_WINDOW.1);
    assert!(rect_of(&app, "folder-list")[3] >= THREE_ROWS);
}

#[test]
fn a_start_on_a_folder_far_down_the_list_shows_its_row() {
    let folders = photo_folders(30);

    let app = listing_with_last_opened(&folders, &folders[27], SHORT_WINDOW);

    assert_eq!(app.sidebar_row_of(&folders[27]), "folder27");
    assert!(app.shows_whole_in_the_folder_list("folder27"));
}

#[test]
fn opening_a_folder_far_down_the_list_scrolls_its_row_into_view() {
    let folders = photo_folders(30);
    let mut app = listing(&folders, SHORT_WINDOW);
    assert!(!app.shows_whole_in_the_folder_list("folder29"));

    app.open_each(&folders[29..]);

    assert_eq!(app.sidebar_row_of(&folders[29]), "folder29");
    assert!(app.shows_whole_in_the_folder_list("folder29"));

    app.open_each(&folders[..1]);

    assert!(app.shows_whole_in_the_folder_list("folder0"));
}

impl Harness {
    fn count_shown_for(&self, row: &str) -> Option<String> {
        let count = format!("{row}-count");
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(count.as_str()))
            .and_then(|element| element.text)
    }

    fn wait_for_every_folder_count(&mut self) {
        self.wait_until("every folder count", |state| {
            (state.folder_list.recent_folders.iter()).all(|row| row.photo_count.is_some())
        });
    }
}

#[test]
fn rows_show_at_once_and_a_changed_folder_count_fills_in_when_it_arrives() {
    let folders = photo_folders(6);
    let mut app = listing(&folders, SIZE);
    app.wait_for_every_folder_count();
    let changed = app.sidebar_row_of(&folders[4]);
    app.runtime
        .update(|state, _| state.folder_list.folder_counts.hold());
    std::fs::write(
        folders[4].path().join("b.jpg"),
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:01", 1),
    )
    .unwrap();

    app.open_each(&folders[1..2]);

    assert!((0..6).all(|position| app.shows(&format!("folder{position}"))));
    assert_eq!(app.count_shown_for(&changed).as_deref(), Some("1"));
    app.runtime
        .update(|state, _| state.folder_list.folder_counts.release());
    app.wait_until("the new count", |state| {
        (state.folder_list.recent_folders.iter()).any(|row| row.photo_count == Some(2))
    });
    assert_eq!(app.count_shown_for(&changed).as_deref(), Some("2"));
}
