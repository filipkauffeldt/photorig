use rune::WheelEvent;

use super::*;
use crate::state::{Filter, canonical};

const CAMERAS: [&str; 2] = ["NIKON Z 6", "NIKON D5"];

fn numbered_photo_folder(count: usize) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..count {
        let name = format!("p{number:03}.jpg");
        let taken = format!("2026:12:01 10:{:02}:{:02}", number / 60, number % 60);
        let contents = jpeg_taken_with(CAMERAS[number % 2], &taken, 1);
        std::fs::write(folder.path().join(name), contents).unwrap();
    }
    folder
}

fn lettered_photo_folder(letters: &str) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (position, letter) in letters.chars().enumerate() {
        let taken = format!("2026:12:01 10:00:{position:02}");
        std::fs::write(
            folder.path().join(format!("{letter}.jpg")),
            jpeg_taken_with("NIKON Z 6", &taken, 1),
        )
        .unwrap();
    }
    folder
}

fn open_in_app(app: &mut Harness, folder: &TempDir) {
    app.runtime.update(|state, transaction| {
        state.open_folder(folder.path(), transaction);
    });
    app.wait_until_the_folder_is_shown();
}

fn click_folder_row_of(app: &mut Harness, folder: &TempDir) {
    let row = app
        .state()
        .folder_list
        .rows()
        .iter()
        .position(|row| row.path == canonical(folder.path()))
        .expect("the folder is listed");
    app.click(&format!("folder{row}"));
    app.wait_until_the_folder_is_shown();
}

fn scroll_the_grid(app: &mut Harness, distance: f32) {
    let (x, y) = app.position("grid");
    app.runtime
        .wheel_event(WheelEvent::new(0.0, distance).at(x, y).notch(true));
    app.settle();
}

fn a_cell_fully_inside_the_grid(app: &Harness) -> usize {
    let [_, grid_top, _, grid_height] = rect_of(app, "grid");
    let inside = |rect: [f32; 4]| rect[1] > grid_top && rect[1] + rect[3] < grid_top + grid_height;
    let mut cells: Vec<usize> = app
        .runtime
        .elements()
        .into_iter()
        .filter(|element| inside(element.rect))
        .filter_map(|element| element.key?.strip_prefix('c')?.parse().ok())
        .collect();
    cells.sort_unstable();
    cells[cells.len() / 2]
}

fn name_of_cursor(app: &Harness) -> String {
    app.state().photos.image_name(app.state().browsing.cursor())
}

fn selected_names(app: &Harness) -> Vec<String> {
    app.selected()
        .into_iter()
        .map(|index| app.state().photos.image_name(index))
        .collect()
}

fn click_photo_named(app: &mut Harness, name: &str) {
    let index = (0..app.state().photos.image_count())
        .find(|&index| app.state().photos.image_name(index) == name)
        .unwrap_or_else(|| panic!("no photo {name}"));
    app.click(&format!("c{index}"));
}

fn command_click_photo_named(app: &mut Harness, name: &str) {
    let index = (0..app.state().photos.image_count())
        .find(|&index| app.state().photos.image_name(index) == name)
        .unwrap_or_else(|| panic!("no photo {name}"));
    app.click_holding(&format!("c{index}"), command());
}

impl Harness {
    pub(super) fn wait_until_the_folder_is_shown(&mut self) {
        self.wait_for_the_capture_facts();
        self.wait_until("the restored view", |state| {
            !state.browsing.is_waiting_to_restore_a_view()
        });
    }
}

#[test]
fn a_folder_comes_back_with_its_selection_cursor_filters_and_search() {
    let first = numbered_photo_folder(40);
    let second = lettered_photo_folder("abc");
    let mut app = open(&first);
    app.click("c10");
    app.click_holding("c14", shift());
    app.type_text("t");
    app.click("filter-tagged");
    app.click("camera0");
    app.command_key('f');
    app.type_text("p01");
    let before = (
        app.selected(),
        app.state().browsing.cursor(),
        app.state().browsing.filter().clone(),
        app.state().browsing.search().edit().text.clone(),
        app.visible_names(),
    );
    assert!(before.2.filters_marks() && before.2.camera.is_some() && before.2.searches());

    open_in_app(&mut app, &second);
    assert_eq!(app.state().browsing.filter(), &Filter::default());
    open_in_app(&mut app, &first);

    let after = (
        app.selected(),
        app.state().browsing.cursor(),
        app.state().browsing.filter().clone(),
        app.state().browsing.search().edit().text.clone(),
        app.visible_names(),
    );
    assert_eq!(after, before);
}

#[test]
fn the_search_field_is_still_open_when_the_folder_comes_back() {
    let first = numbered_photo_folder(20);
    let second = lettered_photo_folder("abc");
    let mut app = open(&first);
    app.command_key('f');
    app.type_text("p00");
    assert!(app.state().browsing.search().is_open());

    open_in_app(&mut app, &second);
    assert!(!app.state().browsing.search().is_open());
    open_in_app(&mut app, &first);

    assert!(app.state().browsing.search().is_open());
    assert_eq!(app.state().browsing.filter().search_text, "p00");
    assert_eq!(app.visible_names().len(), 10);
}

#[test]
fn the_grid_scroll_comes_back_with_the_current_photo_where_it_was() {
    let first = numbered_photo_folder(200);
    let second = lettered_photo_folder("abc");
    let mut app = open(&first);
    scroll_the_grid(&mut app, -1200.0);
    scroll_the_grid(&mut app, -1200.0);
    let scrolled = app.state().browsing.grid().scroll_offset();
    assert!(scrolled > 0.0);
    let visible_cell = a_cell_fully_inside_the_grid(&app);
    app.click(&format!("c{visible_cell}"));
    assert_eq!(app.state().browsing.cursor(), visible_cell);
    let cursor_top = rect_of(&app, &format!("c{visible_cell}"))[1];

    open_in_app(&mut app, &second);
    open_in_app(&mut app, &first);

    assert_eq!(app.state().browsing.cursor(), visible_cell);
    let restored_top = rect_of(&app, &format!("c{visible_cell}"))[1];
    assert!(
        (restored_top - cursor_top).abs() < 1.0,
        "{restored_top} {cursor_top}"
    );
}

#[test]
fn a_folder_opened_for_the_first_time_starts_on_its_first_photo_without_filters() {
    let first = numbered_photo_folder(20);
    let second = numbered_photo_folder(20);
    let mut app = open(&first);
    app.click("c5");
    app.click("filter-tagged");
    app.click("camera0");

    open_in_app(&mut app, &second);

    assert_eq!(app.state().browsing.cursor(), 0);
    assert_eq!(app.selected(), [0]);
    assert_eq!(app.state().browsing.filter(), &Filter::default());
}

#[test]
fn a_folder_left_through_the_sidebar_comes_back_as_it_was() {
    let first = lettered_photo_folder("abcdef");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    open_in_app(&mut app, &second);
    open_in_app(&mut app, &first);
    click_photo_named(&mut app, "c.jpg");
    command_click_photo_named(&mut app, "e.jpg");

    click_folder_row_of(&mut app, &second);
    assert_eq!(app.visible_names(), ["u.jpg", "v.jpg", "w.jpg"]);
    click_folder_row_of(&mut app, &first);

    assert_eq!(selected_names(&app), ["c.jpg", "e.jpg"]);
    assert_eq!(name_of_cursor(&app), "e.jpg");
}

#[test]
fn a_folder_left_through_the_switcher_comes_back_as_it_was() {
    let first = lettered_photo_folder("abcdef");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    open_in_app(&mut app, &second);
    open_in_app(&mut app, &first);
    click_photo_named(&mut app, "d.jpg");

    app.runtime.update(|state, transaction| {
        state.apply(photorig_core::Action::SwitchFolder, transaction);
        state.switch_to_selected_folder(transaction);
    });
    app.wait_until_the_folder_is_shown();
    app.runtime.update(|state, transaction| {
        state.apply(photorig_core::Action::SwitchFolder, transaction);
        state.switch_to_selected_folder(transaction);
    });
    app.wait_until_the_folder_is_shown();

    assert_eq!(state_path(&app), Some(canonical(first.path())));
    assert_eq!(name_of_cursor(&app), "d.jpg");
    assert_eq!(selected_names(&app), ["d.jpg"]);
}

fn state_path(app: &Harness) -> Option<PathBuf> {
    app.state().folder.path.clone()
}

#[test]
fn a_photo_deleted_while_away_is_dropped_from_the_selection() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "b.jpg");
    command_click_photo_named(&mut app, "d.jpg");
    open_in_app(&mut app, &second);

    std::fs::remove_file(first.path().join("b.jpg")).unwrap();
    open_in_app(&mut app, &first);

    assert_eq!(app.visible_names(), ["a.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    assert_eq!(selected_names(&app), ["d.jpg"]);
    assert_eq!(name_of_cursor(&app), "d.jpg");
}

#[test]
fn the_cursor_of_a_photo_deleted_while_away_moves_to_its_neighbour() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "c.jpg");
    open_in_app(&mut app, &second);

    std::fs::remove_file(first.path().join("c.jpg")).unwrap();
    open_in_app(&mut app, &first);

    assert_eq!(name_of_cursor(&app), "d.jpg");
    assert_eq!(selected_names(&app), ["d.jpg"]);
}

#[test]
fn the_cursor_at_the_end_of_a_folder_moves_back_when_its_photo_was_deleted() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "e.jpg");
    open_in_app(&mut app, &second);

    std::fs::remove_file(first.path().join("e.jpg")).unwrap();
    open_in_app(&mut app, &first);

    assert_eq!(name_of_cursor(&app), "d.jpg");
}

#[test]
fn a_folder_closed_with_its_cross_and_opened_again_gets_its_place_back() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "d.jpg");
    app.click("filter-tagged");
    let filter = app.state().browsing.filter().clone();
    open_in_app(&mut app, &second);

    app.click("close-folder1");
    app.wait_until_the_folder_is_shown();
    assert_eq!(app.state().folder_list.rows().len(), 1);
    open_in_app(&mut app, &first);

    assert_eq!(name_of_cursor(&app), "d.jpg");
    assert_eq!(app.state().browsing.filter(), &filter);
}

#[test]
fn closing_the_open_folder_keeps_its_place_for_when_it_is_opened_again() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    open_in_app(&mut app, &second);
    open_in_app(&mut app, &first);
    click_photo_named(&mut app, "d.jpg");

    app.command_key('w');
    app.wait_until_the_folder_is_shown();
    assert_eq!(state_path(&app), Some(canonical(second.path())));
    open_in_app(&mut app, &first);

    assert_eq!(name_of_cursor(&app), "d.jpg");
}

#[test]
fn a_folder_that_was_left_while_it_was_still_restoring_keeps_its_filters() {
    let first = numbered_photo_folder(30);
    let second = lettered_photo_folder("abc");
    let mut app = open(&first);
    app.click("filter-tagged");
    app.click("camera0");
    let filter = app.state().browsing.filter().clone();
    open_in_app(&mut app, &second);
    app.runtime.update(|state, transaction| {
        state.open_folder(first.path(), transaction);
    });
    app.runtime.update(|state, transaction| {
        state.open_folder(second.path(), transaction);
    });
    app.wait_until_the_folder_is_shown();

    open_in_app(&mut app, &first);

    assert_eq!(app.state().browsing.filter(), &filter);
}

const SAVED_STATE_FILE: &str = "folder-views.toml";
const CURSOR_ON_D: &str = "cursor = \"d.jpg\"";

impl Harness {
    fn saved_folder_state(&self) -> String {
        (self.saved_state().folder_views_oldest_first.iter())
            .map(|view| format!("[[folder]]\n{}", toml::to_string(view).unwrap()))
            .collect()
    }

    fn forget_the_saved_folder_state(&self) {
        self.state().wait_for_the_state_to_be_written();
        let database = rusqlite::Connection::open(self.config_file("state.sqlite")).unwrap();
        database.execute("DELETE FROM folder_views", []).unwrap();
    }

    fn quit(&mut self) {
        self.runtime.update(|state, _| state.save_before_closing());
    }

    fn wait_for_the_state_to_be_saved(&mut self) {
        self.runtime.frame(1.5);
        self.runtime.frame(1.5);
        self.state().wait_for_the_state_to_be_written();
    }

    fn restarted(self) -> Harness {
        let mut reopened = restart(self);
        reopened.wait_until_the_folder_is_shown();
        reopened
    }
}

fn what_the_user_sees(app: &Harness) -> (Vec<usize>, usize, Filter, String, bool, Vec<String>) {
    (
        app.selected(),
        app.state().browsing.cursor(),
        app.state().browsing.filter().clone(),
        app.state().browsing.search().edit().text.clone(),
        app.state().browsing.search().is_open(),
        app.visible_names(),
    )
}

#[test]
fn a_restart_brings_back_the_selection_cursor_filters_and_search() {
    let folder = numbered_photo_folder(40);
    let mut app = open(&folder);
    app.click("c10");
    app.click_holding("c14", shift());
    app.type_text("t");
    app.click("filter-tagged");
    app.click("camera0");
    app.command_key('f');
    app.type_text("p01");
    let before = what_the_user_sees(&app);
    assert!(before.2.filters_marks() && before.2.camera.is_some() && before.2.searches());
    app.quit();

    let app = app.restarted();

    assert_eq!(what_the_user_sees(&app), before);
}

#[test]
fn a_restart_brings_back_the_compare_panes() {
    let folder = lettered_photo_folder("abcdef");
    let mut app = open(&folder);
    click_photo_named(&mut app, "b.jpg");
    command_click_photo_named(&mut app, "d.jpg");
    app.type_text("v");
    let before = app.state().browsing.compare_panes().to_vec();
    assert_eq!(before.len(), 2);
    app.quit();

    let app = app.restarted();

    assert_eq!(app.state().browsing.compare_panes(), before);
}

#[test]
fn a_restart_brings_back_the_grid_scroll_with_the_current_photo_where_it_was() {
    let folder = numbered_photo_folder(200);
    let mut app = open(&folder);
    scroll_the_grid(&mut app, -1200.0);
    scroll_the_grid(&mut app, -1200.0);
    let visible_cell = a_cell_fully_inside_the_grid(&app);
    app.click(&format!("c{visible_cell}"));
    let cursor_top = rect_of(&app, &format!("c{visible_cell}"))[1];
    app.quit();

    let app = app.restarted();

    assert_eq!(app.state().browsing.cursor(), visible_cell);
    let restored_top = rect_of(&app, &format!("c{visible_cell}"))[1];
    assert!(
        (restored_top - cursor_top).abs() < 1.0,
        "{restored_top} {cursor_top}"
    );
}

#[test]
fn a_folder_read_before_the_first_frame_comes_back_with_its_scroll() {
    let folder = numbered_photo_folder(200);
    let other = lettered_photo_folder("abc");
    let mut app = open(&folder);
    scroll_the_grid(&mut app, -1200.0);
    app.runtime.frame(1.0);
    app.settle();
    let visible_cell = a_cell_fully_inside_the_grid(&app);
    app.click(&format!("c{visible_cell}"));
    let cursor_top = rect_of(&app, &format!("c{visible_cell}"))[1];
    app.runtime
        .update(|state, transaction| state.open_folder(other.path(), transaction));
    app.wait_until("the other folder", |state| state.photos.image_count() == 3);
    app.wait_until_the_folder_is_shown();

    app.runtime.update(|state, _| {
        let waker = state.waker.take();
        state.open_folder(folder.path(), &mut rune::Tx::default());
        state.finish_listing_folders(&mut rune::Tx::default());
        assert!(state.photos.has_read_every_photo());
        state.waker = waker;
    });
    app.wait_until_the_folder_is_shown();

    let restored_top = rect_of(&app, &format!("c{visible_cell}"))[1];
    assert!(
        (restored_top - cursor_top).abs() < 1.0,
        "{restored_top} {cursor_top}"
    );
}

#[test]
fn a_folder_given_on_the_command_line_comes_back_with_its_cursor_and_scroll() {
    let folder = numbered_photo_folder(200);
    let mut app = open(&folder);
    scroll_the_grid(&mut app, -1200.0);
    scroll_the_grid(&mut app, -1200.0);
    let visible_cell = a_cell_fully_inside_the_grid(&app);
    app.click(&format!("c{visible_cell}"));
    let cursor_top = rect_of(&app, &format!("c{visible_cell}"))[1];
    app.quit();
    let Harness { runtime, config } = app;
    drop(runtime);

    let mut reopened = launch_with_config(
        Options {
            folder: Some(folder.path().to_owned()),
            ..Options::default()
        },
        config,
    );
    reopened.wait_until_the_folder_is_shown();

    assert_eq!(reopened.state().browsing.cursor(), visible_cell);
    assert!(reopened.state().browsing.grid().scroll_offset() > 0.0);
    let restored_top = rect_of(&reopened, &format!("c{visible_cell}"))[1];
    assert!(
        (restored_top - cursor_top).abs() < 1.0,
        "{restored_top} {cursor_top}"
    );
}

#[test]
fn a_folder_that_was_not_open_at_quit_gets_its_state_back_when_it_is_opened_after_a_restart() {
    let first = lettered_photo_folder("abcdef");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "c.jpg");
    command_click_photo_named(&mut app, "e.jpg");
    open_in_app(&mut app, &second);
    click_photo_named(&mut app, "v.jpg");
    app.quit();

    let mut app = app.restarted();
    assert_eq!(name_of_cursor(&app), "v.jpg");
    click_folder_row_of(&mut app, &first);

    assert_eq!(selected_names(&app), ["c.jpg", "e.jpg"]);
    assert_eq!(name_of_cursor(&app), "e.jpg");
}

#[test]
fn a_photo_deleted_while_cull_was_closed_is_dropped_after_a_restart() {
    let folder = lettered_photo_folder("abcde");
    let mut app = open(&folder);
    click_photo_named(&mut app, "b.jpg");
    command_click_photo_named(&mut app, "d.jpg");
    app.quit();
    let Harness { runtime, config } = app;
    drop(runtime);
    std::fs::remove_file(folder.path().join("b.jpg")).unwrap();

    let mut reopened = launch_with_config(Options::default(), config);
    reopened.wait_until_the_folder_is_shown();

    assert_eq!(selected_names(&reopened), ["d.jpg"]);
    assert_eq!(name_of_cursor(&reopened), "d.jpg");
}

#[test]
fn the_cursor_of_a_photo_deleted_while_cull_was_closed_moves_to_its_neighbour() {
    let folder = lettered_photo_folder("abcde");
    let mut app = open(&folder);
    click_photo_named(&mut app, "c.jpg");
    app.quit();
    let Harness { runtime, config } = app;
    drop(runtime);
    std::fs::remove_file(folder.path().join("c.jpg")).unwrap();

    let mut reopened = launch_with_config(Options::default(), config);
    reopened.wait_until_the_folder_is_shown();

    assert_eq!(name_of_cursor(&reopened), "d.jpg");
}

#[test]
fn removing_a_folder_from_the_list_keeps_its_saved_state_across_a_restart() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "d.jpg");
    open_in_app(&mut app, &second);
    app.quit();
    assert!(app.saved_folder_state().contains(CURSOR_ON_D));

    app.runtime.update(|state, transaction| {
        state.close_folder(first.path(), transaction);
    });
    app.settle();

    assert!(app.saved_folder_state().contains(CURSOR_ON_D));
    let mut app = app.restarted();
    open_in_app(&mut app, &first);
    assert_eq!(name_of_cursor(&app), "d.jpg");
}

#[test]
fn folders_that_are_gone_from_the_disk_keep_their_saved_state_at_start() {
    let kept = lettered_photo_folder("abc");
    let vanished = lettered_photo_folder("xyz");
    let mut app = open(&vanished);
    open_in_app(&mut app, &kept);
    app.quit();
    let vanished_path = canonical(vanished.path());
    assert!(
        app.saved_folder_state()
            .contains(&*vanished_path.to_string_lossy())
    );
    let Harness { runtime, config } = app;
    drop(runtime);
    drop(vanished);

    let mut reopened = launch_with_config(Options::default(), config);
    reopened.wait_until_the_folder_is_shown();
    reopened.quit();

    assert!(
        reopened
            .saved_folder_state()
            .contains(&*vanished_path.to_string_lossy())
    );
}

#[test]
fn a_corrupt_state_file_starts_fresh_and_is_kept_as_bad() {
    let config = tempfile::tempdir().unwrap();
    let garbage = "this is [[not toml at all";
    std::fs::write(config.path().join(SAVED_STATE_FILE), garbage).unwrap();

    let app = synthetic_with_config(5, config);

    assert_eq!(app.state().photos.photo_count(), 5);
    assert_eq!(
        std::fs::read_to_string(app.config_file("folder-views.toml.bad")).unwrap(),
        garbage
    );
    assert!(!app.config_file(SAVED_STATE_FILE).exists());
    assert!(!app.shows("toast"));
}

#[test]
fn a_state_file_of_the_wrong_shape_starts_fresh_and_is_kept_as_bad() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join(SAVED_STATE_FILE),
        "version = 1\n[[folder]]\npath = 7\n",
    )
    .unwrap();

    let app = synthetic_with_config(5, config);

    assert!(app.config_file("folder-views.toml.bad").exists());
}

#[test]
fn only_the_200_most_recently_used_folders_are_kept() {
    let folders: Vec<TempDir> = (0..205).map(|_| lettered_photo_folder("a")).collect();
    let mut app = open(&folders[0]);
    app.runtime.update(|state, _| {
        state.folder_list.history.recent_folders = (folders.iter())
            .map(|folder| canonical(folder.path()))
            .collect();
    });
    for folder in &folders[1..] {
        open_in_app(&mut app, folder);
    }
    app.quit();

    let saved = app.saved_folder_state();

    assert_eq!(saved.matches("[[folder]]").count(), 200);
    assert!(!saved.contains(&*canonical(folders[0].path()).to_string_lossy()));
    assert!(saved.contains(&*canonical(folders[204].path()).to_string_lossy()));
}

#[test]
fn the_state_is_written_when_the_user_switches_folder() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "d.jpg");

    open_in_app(&mut app, &second);

    assert!(app.saved_folder_state().contains(CURSOR_ON_D));
}

#[test]
fn the_state_is_written_at_most_about_once_a_second() {
    let folder = lettered_photo_folder("abcde");
    let mut app = open(&folder);
    app.wait_for_the_state_to_be_saved();
    click_photo_named(&mut app, "b.jpg");
    app.wait_for_the_state_to_be_saved();
    click_photo_named(&mut app, "d.jpg");
    let just_after_the_click = app.saved_folder_state();

    assert!(!just_after_the_click.contains(CURSOR_ON_D));
    app.wait_for_the_state_to_be_saved();
    assert!(app.saved_folder_state().contains(CURSOR_ON_D));
}

#[test]
fn nothing_is_written_while_the_folder_view_stays_as_it_was() {
    let folder = lettered_photo_folder("abcde");
    let mut app = open(&folder);
    app.wait_for_the_state_to_be_saved();
    app.forget_the_saved_folder_state();

    app.wait_for_the_state_to_be_saved();
    app.wait_for_the_state_to_be_saved();

    assert_eq!(app.saved_folder_state(), "");
}

#[test]
fn the_state_is_written_again_once_the_folder_view_changes() {
    let folder = lettered_photo_folder("abcde");
    let mut app = open(&folder);
    app.wait_for_the_state_to_be_saved();
    app.forget_the_saved_folder_state();

    click_photo_named(&mut app, "d.jpg");
    app.wait_for_the_state_to_be_saved();

    assert!(app.saved_folder_state().contains(CURSOR_ON_D));
}

#[test]
fn closing_has_the_latest_state_on_disk_before_it_returns() {
    let folder = lettered_photo_folder("abcde");
    let mut app = open(&folder);
    app.wait_for_the_state_to_be_saved();
    click_photo_named(&mut app, "d.jpg");

    app.quit();

    let saved = crate::saved_state::saved_in(&app.config_file("state.sqlite"));
    let cursor = &saved.folder_views_oldest_first[0].cursor;
    assert_eq!(cursor.as_deref(), Some("d.jpg"));
}

#[test]
fn saving_the_state_does_not_keep_the_window_drawing() {
    let folder = lettered_photo_folder("abcde");
    let mut app = open(&folder);
    click_photo_named(&mut app, "c.jpg");
    app.wait_for_the_state_to_be_saved();

    for _ in 0..4 {
        assert!(!app.runtime.frame(1.5));
    }
}

const BIG_FOLDER_PHOTOS: usize = 1_000;
const CURSOR_PHOTO_IN_BIG_FOLDER: usize = 500;
const PHOTOS_SAVED_AROUND_THE_CURSOR: usize = 201;

fn big_folder_with_the_cursor_in_the_middle() -> (TempDir, Harness) {
    let folder = numbered_photo_folder(BIG_FOLDER_PHOTOS);
    let mut app = open(&folder);
    app.runtime.update(|state, transaction| {
        state.move_cursor(CURSOR_PHOTO_IN_BIG_FOLDER, transaction);
    });
    app.settle();
    app.quit();
    (folder, app)
}

#[test]
fn a_big_folder_saves_only_the_photos_around_the_cursor() {
    let (_folder, app) = big_folder_with_the_cursor_in_the_middle();

    let saved = app.saved_state().folder_views_oldest_first;

    let photos = &saved[0].photos_around_the_cursor;
    assert_eq!(photos.len(), PHOTOS_SAVED_AROUND_THE_CURSOR);
    assert_eq!(photos[0], "p400.jpg");
    assert_eq!(photos[PHOTOS_SAVED_AROUND_THE_CURSOR - 1], "p600.jpg");
}

#[test]
fn the_cursor_of_a_photo_deleted_in_a_big_folder_moves_to_its_neighbour_after_a_restart() {
    let (folder, app) = big_folder_with_the_cursor_in_the_middle();
    let Harness { runtime, config } = app;
    drop(runtime);
    std::fs::remove_file(folder.path().join("p500.jpg")).unwrap();

    let mut reopened = launch_with_config(Options::default(), config);
    reopened.wait_until_the_folder_is_shown();

    assert_eq!(name_of_cursor(&reopened), "p501.jpg");
}
