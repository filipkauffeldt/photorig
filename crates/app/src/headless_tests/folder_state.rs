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
        .recent_folders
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
    app.state().image_name(app.state().cursor)
}

fn selected_names(app: &Harness) -> Vec<String> {
    app.selected()
        .into_iter()
        .map(|index| app.state().image_name(index))
        .collect()
}

fn click_photo_named(app: &mut Harness, name: &str) {
    let index = (0..app.state().image_count())
        .find(|&index| app.state().image_name(index) == name)
        .unwrap_or_else(|| panic!("no photo {name}"));
    app.click(&format!("c{index}"));
}

fn command_click_photo_named(app: &mut Harness, name: &str) {
    let index = (0..app.state().image_count())
        .find(|&index| app.state().image_name(index) == name)
        .unwrap_or_else(|| panic!("no photo {name}"));
    app.click_holding(&format!("c{index}"), command());
}

impl Harness {
    fn wait_until_the_folder_is_shown(&mut self) {
        self.wait_for_the_capture_facts();
        self.wait_until("the restored view", |state| {
            !state.is_waiting_to_restore_a_view()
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
    app.click("filter-untagged");
    app.click("camera0");
    app.command_key('f');
    app.type_text("p01");
    let before = (
        app.selected(),
        app.state().cursor,
        app.state().filter.clone(),
        app.state().search.edit.text.clone(),
        app.visible_names(),
    );
    assert!(before.2.filters_marks() && before.2.camera.is_some() && before.2.searches());

    open_in_app(&mut app, &second);
    assert_eq!(app.state().filter, Filter::default());
    open_in_app(&mut app, &first);

    let after = (
        app.selected(),
        app.state().cursor,
        app.state().filter.clone(),
        app.state().search.edit.text.clone(),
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
    assert!(app.state().search.open);

    open_in_app(&mut app, &second);
    assert!(!app.state().search.open);
    open_in_app(&mut app, &first);

    assert!(app.state().search.open);
    assert_eq!(app.state().filter.search_text, "p00");
    assert_eq!(app.visible_names().len(), 10);
}

#[test]
fn the_grid_scroll_comes_back_with_the_current_photo_where_it_was() {
    let first = numbered_photo_folder(200);
    let second = lettered_photo_folder("abc");
    let mut app = open(&first);
    scroll_the_grid(&mut app, -1200.0);
    scroll_the_grid(&mut app, -1200.0);
    let scrolled = app.state().grid.scroll_offset.get();
    assert!(scrolled > 0.0);
    let visible_cell = a_cell_fully_inside_the_grid(&app);
    app.click(&format!("c{visible_cell}"));
    assert_eq!(app.state().cursor, visible_cell);
    let cursor_top = rect_of(&app, &format!("c{visible_cell}"))[1];

    open_in_app(&mut app, &second);
    open_in_app(&mut app, &first);

    assert_eq!(app.state().cursor, visible_cell);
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
    app.click("filter-untagged");
    app.click("camera0");

    open_in_app(&mut app, &second);

    assert_eq!(app.state().cursor, 0);
    assert_eq!(app.selected(), [0]);
    assert_eq!(app.state().filter, Filter::default());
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
        state.apply(cull_core::Action::SwitchFolder, transaction);
        state.switch_to_selected_folder(transaction);
    });
    app.wait_until_the_folder_is_shown();
    app.runtime.update(|state, transaction| {
        state.apply(cull_core::Action::SwitchFolder, transaction);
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
fn removing_a_folder_from_the_list_forgets_its_state() {
    let first = lettered_photo_folder("abcde");
    let second = lettered_photo_folder("uvw");
    let mut app = open(&first);
    click_photo_named(&mut app, "d.jpg");
    app.click("filter-untagged");
    open_in_app(&mut app, &second);

    app.runtime.update(|state, transaction| {
        state.close_folder(first.path(), transaction);
    });
    app.settle();
    open_in_app(&mut app, &first);

    assert_eq!(name_of_cursor(&app), "a.jpg");
    assert_eq!(app.state().filter, Filter::default());
    assert_eq!(app.visible_names().len(), 5);
}

#[test]
fn closing_the_open_folder_forgets_its_state() {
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

    assert_eq!(name_of_cursor(&app), "a.jpg");
}

#[test]
fn a_folder_that_was_left_while_it_was_still_restoring_keeps_its_filters() {
    let first = numbered_photo_folder(30);
    let second = lettered_photo_folder("abc");
    let mut app = open(&first);
    app.click("filter-untagged");
    app.click("camera0");
    let filter = app.state().filter.clone();
    open_in_app(&mut app, &second);
    app.runtime.update(|state, transaction| {
        state.open_folder(first.path(), transaction);
    });
    app.runtime.update(|state, transaction| {
        state.open_folder(second.path(), transaction);
    });
    app.wait_until_the_folder_is_shown();

    open_in_app(&mut app, &first);

    assert_eq!(app.state().filter, filter);
}
