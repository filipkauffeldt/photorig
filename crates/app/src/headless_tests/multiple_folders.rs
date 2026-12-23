use photorig_core::Action;
use rune::{PhysicalKeyCode, TextEdit};

use super::*;
use crate::folder_identity::ViewedFolders;
use crate::settings::MultipleFolders;
use crate::state::{Overlay, canonical};
use crate::theme::size;

struct Shoots {
    aik: TempDir,
    hammarby: TempDir,
    degerfors: TempDir,
}

fn shoot(photos: &[(&str, &str)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, second) in photos {
        let taken = format!("2026:11:29 15:00:{second}");
        std::fs::write(
            folder.path().join(name),
            jpeg_taken_with("NIKON Z 6", &taken, 1),
        )
        .unwrap();
    }
    folder
}

fn three_shoots() -> (Shoots, Harness) {
    let shoots = Shoots {
        aik: shoot(&[("_DSC0001.jpg", "05"), ("_DSC0002.jpg", "07")]),
        hammarby: shoot(&[("_DSC0001.jpg", "05"), ("_DSC0003.jpg", "01")]),
        degerfors: shoot(&[("DIF_ORG_01.jpg", "06")]),
    };
    let mut app = open(&shoots.aik);
    app.wait_until_every_photo_is_read();
    app.view_in_turn(&[&shoots.hammarby, &shoots.degerfors]);
    (shoots, app)
}

fn control() -> Mods {
    Mods {
        ctrl: true,
        cmd: !cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

impl Harness {
    fn view_in_turn(&mut self, folders: &[&TempDir]) {
        for folder in folders {
            self.runtime.update(|state, transaction| {
                state.open_folder(folder.path(), transaction);
            });
            self.wait_until_every_photo_is_read();
        }
    }

    fn wait_until_every_photo_is_read(&mut self) {
        self.wait_until("every photo read", |state| {
            state.photos.has_read_every_photo()
        });
    }

    fn row_of(&self, folder: &TempDir) -> String {
        let wanted = canonical(folder.path());
        let position = (self.state().folder_list.rows().iter())
            .position(|row| row.path == wanted)
            .unwrap_or_else(|| panic!("{wanted:?} is not listed"));
        format!("folder{position}")
    }

    fn click_folder(&mut self, folder: &TempDir, mods: Mods) {
        let row = self.row_of(folder);
        self.click_holding(&row, mods);
        self.wait_for_the_capture_facts();
    }

    fn viewed(&self) -> Vec<PathBuf> {
        let mut members = self.state().folder.members.clone();
        members.sort();
        members
    }

    fn visible_paths(&self) -> Vec<PathBuf> {
        let state = self.state();
        (state.browsing.order().visible().iter())
            .map(|&index| state.photos.records()[index].path.clone())
            .collect()
    }

    fn index_of(&self, folder: &TempDir, name: &str) -> usize {
        let wanted = canonical(folder.path()).join(name);
        (self.state().photos.records().iter())
            .position(|record| record.path == wanted)
            .unwrap_or_else(|| panic!("{wanted:?} is not shown"))
    }

    fn put_cursor_on(&mut self, folder: &TempDir, name: &str) {
        let index = self.index_of(folder, name);
        self.runtime.update(|state, transaction| {
            state.browsing.leave_the_cursor_to_the_user();
            state.move_cursor(index, transaction);
        });
        self.settle();
    }

    fn cursor_path(&self) -> PathBuf {
        let state = self.state();
        state.photos.records()[state.browsing.cursor()].path.clone()
    }

    fn switch_with_control_tab(&mut self) {
        let control_key = |mods, pressed| PhysicalInput::Key {
            key: PhysicalKeyCode::ControlLeft,
            mods,
            pressed,
            repeat: false,
            text: None,
            consumed_mods: Mods::default(),
        };
        self.runtime
            .physical_input(control_key(Mods::default(), true));
        self.key_with(Key::Tab, control());
        self.runtime.physical_input(control_key(control(), false));
        self.settle();
        self.wait_for_the_capture_facts();
    }

    fn element(&self, key: &str) -> rune::ElementInfo {
        (self.runtime.elements().into_iter())
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"))
    }

    fn fill_of_row(&self, folder: &TempDir) -> rune::Color {
        self.element(&self.row_of(folder)).fill
    }

    fn text_of(&self, key: &str) -> Option<String> {
        self.element(key).text
    }

    fn show_grouped_by_folder(&mut self) {
        self.runtime.update(|state, transaction| {
            state.show_multiple_folders(MultipleFolders::GroupedByFolder, transaction);
        });
        self.settle();
    }
}

fn canonical_paths(folders: &[&TempDir]) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = (folders.iter())
        .map(|folder| canonical(folder.path()))
        .collect();
    paths.sort();
    paths
}

fn in_folder(folder: &TempDir, name: &str) -> PathBuf {
    canonical(folder.path()).join(name)
}

#[test]
fn the_multiple_folders_setting_is_chosen_in_display_settings_and_survives_a_restart() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-display");

    app.click("multiple-folders-trigger");
    app.click_text("Grouped by folder");

    assert_eq!(
        app.state().settings.general.multiple_folders,
        MultipleFolders::GroupedByFolder
    );
    assert!(
        app.saved_settings()
            .contains("multiple_folders = \"grouped_by_folder\"")
    );
    let reopened = restart(app);
    assert_eq!(
        reopened.state().settings.general.multiple_folders,
        MultipleFolders::GroupedByFolder
    );
}

#[test]
fn a_plain_click_views_only_that_folder() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());

    app.click_folder(&shoots.hammarby, Mods::default());

    assert_eq!(app.viewed(), canonical_paths(&[&shoots.hammarby]));
    assert_eq!(app.state().photos.image_count(), 2);
}

#[test]
fn control_click_adds_and_removes_a_folder_and_the_last_one_stays() {
    let (shoots, mut app) = three_shoots();

    app.click_folder(&shoots.aik, command());
    assert_eq!(
        app.viewed(),
        canonical_paths(&[&shoots.aik, &shoots.degerfors])
    );
    assert_eq!(app.state().photos.image_count(), 3);
    assert!(app.shows_text("3 photos · 2 folders · 0 tagged · 1 selected"));

    app.click_folder(&shoots.degerfors, command());
    assert_eq!(app.viewed(), canonical_paths(&[&shoots.aik]));

    app.click_folder(&shoots.aik, command());
    assert_eq!(app.viewed(), canonical_paths(&[&shoots.aik]));
    assert_eq!(app.state().photos.image_count(), 2);
}

#[test]
fn every_folder_in_the_view_gets_the_selected_fill_and_its_own_count() {
    let (shoots, mut app) = three_shoots();

    app.click_folder(&shoots.aik, command());
    app.wait_until("the count of every folder", |state| {
        state.photo_count_of_every_folder() == Some(5)
    });

    assert_eq!(
        app.fill_of_row(&shoots.aik),
        app.fill_of_row(&shoots.degerfors)
    );
    assert_ne!(
        app.fill_of_row(&shoots.aik),
        app.fill_of_row(&shoots.hammarby)
    );
    let aik_count = format!("{}-count", app.row_of(&shoots.aik));
    let degerfors_count = format!("{}-count", app.row_of(&shoots.degerfors));
    assert_eq!(app.text_of(&aik_count).as_deref(), Some("2"));
    assert_eq!(app.text_of(&degerfors_count).as_deref(), Some("1"));
    assert_eq!(app.text_of("folder-all-count").as_deref(), Some("5"));
}

#[test]
fn shift_click_views_the_run_of_rows_from_the_anchor_nested_rows_included() {
    let parent = tempfile::tempdir().unwrap();
    let export = parent.path().join("Export");
    std::fs::create_dir(&export).unwrap();
    for (folder, name) in [(parent.path(), "a.jpg"), (export.as_path(), "e.jpg")] {
        let photo = jpeg_taken_with("NIKON Z 6", "2026:11:29 15:00:00", 1);
        std::fs::write(folder.join(name), photo).unwrap();
    }
    let other = shoot(&[("o.jpg", "01")]);
    let away = shoot(&[("w.jpg", "02")]);
    let mut app = open(&away);
    for folder in [other.path(), parent.path(), export.as_path()] {
        app.runtime
            .update(|state, transaction| state.open_folder(folder, transaction));
        app.settle();
    }
    app.wait_for_the_capture_facts();
    let names: Vec<String> = (app.state().folder_list.rows().iter())
        .map(|row| row.name.clone())
        .collect();
    let parent_name = crate::library::file_name(&canonical(parent.path()));
    assert_eq!(names[..2], [parent_name, "Export".to_owned()]);

    app.click("folder0");
    app.click_holding("folder2", shift());
    app.wait_for_the_capture_facts();

    let mut expected = vec![
        canonical(parent.path()),
        canonical(&export),
        canonical(other.path()),
    ];
    expected.sort();
    assert_eq!(app.viewed(), expected);
    assert_eq!(app.state().photos.image_count(), 3);
}

#[test]
fn folders_read_before_sort_by_sidebar_order_the_moment_they_are_viewed_together() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());
    app.wait_until_every_photo_is_read();

    let hammarby = canonical(shoots.hammarby.path());
    app.runtime.update(|state, transaction| {
        state.click_folder_row(&hammarby, command(), transaction);
    });
    app.settle();

    assert_eq!(
        app.visible_paths(),
        [
            in_folder(&shoots.hammarby, "_DSC0003.jpg"),
            in_folder(&shoots.hammarby, "_DSC0001.jpg"),
            in_folder(&shoots.aik, "_DSC0001.jpg"),
            in_folder(&shoots.degerfors, "DIF_ORG_01.jpg"),
            in_folder(&shoots.aik, "_DSC0002.jpg"),
        ]
    );
}

#[test]
fn mixed_folders_sort_as_one_set_and_ties_break_by_sidebar_order() {
    let (shoots, mut app) = three_shoots();

    app.click_folder(&shoots.aik, command());
    app.click_folder(&shoots.hammarby, command());

    assert_eq!(
        app.visible_paths(),
        [
            in_folder(&shoots.hammarby, "_DSC0003.jpg"),
            in_folder(&shoots.hammarby, "_DSC0001.jpg"),
            in_folder(&shoots.aik, "_DSC0001.jpg"),
            in_folder(&shoots.degerfors, "DIF_ORG_01.jpg"),
            in_folder(&shoots.aik, "_DSC0002.jpg"),
        ]
    );
    assert!(app.state().browsing.order().sections().is_empty());
}

#[test]
fn each_section_heading_sits_one_heading_height_above_its_first_row_of_photos() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());
    app.click_folder(&shoots.hammarby, command());
    app.show_grouped_by_folder();

    let order = app.state().browsing.order();
    let headed_photos: Vec<(usize, usize)> = (order.sections().iter())
        .map(|section| (section.folder, order.grid()[section.positions.start]))
        .collect();
    let row_height = app.state().grid_layout().row_height;

    for &(folder, index) in &headed_photos {
        let heading_top = rect_of(&app, &format!("g{folder}"))[1];
        let photo_top = rect_of(&app, &format!("c{index}"))[1];
        assert_eq!(photo_top, heading_top + size::GROUP_HEADING);
    }
    let top_of = |(_, index): (usize, usize)| rect_of(&app, &format!("c{index}"))[1];
    assert_eq!(
        top_of(headed_photos[2]) - top_of(headed_photos[1]),
        row_height + size::GROUP_HEADING
    );
}

#[test]
fn grouped_folders_show_sections_in_sidebar_order_sorted_within_and_arrows_and_pages_cross_them() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());
    app.click_folder(&shoots.hammarby, command());

    app.show_grouped_by_folder();

    assert_eq!(
        app.visible_paths(),
        [
            in_folder(&shoots.degerfors, "DIF_ORG_01.jpg"),
            in_folder(&shoots.hammarby, "_DSC0003.jpg"),
            in_folder(&shoots.hammarby, "_DSC0001.jpg"),
            in_folder(&shoots.aik, "_DSC0001.jpg"),
            in_folder(&shoots.aik, "_DSC0002.jpg"),
        ]
    );
    let degerfors_name = crate::library::file_name(&canonical(shoots.degerfors.path()));
    assert_eq!(app.text_of("section0-name"), Some(degerfors_name));
    assert_eq!(app.text_of("section1-count").as_deref(), Some("2"));
    assert!(app.shows("section2-name"));
    assert!(app.position("section1-name").1 > app.position("section0-name").1);
    app.put_cursor_on(&shoots.degerfors, "DIF_ORG_01.jpg");
    app.press(Key::Down);
    assert_eq!(
        app.cursor_path(),
        in_folder(&shoots.hammarby, "_DSC0003.jpg")
    );
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.cursor_path(), in_folder(&shoots.aik, "_DSC0001.jpg"));
    app.press(Key::Up);
    assert_eq!(
        app.cursor_path(),
        in_folder(&shoots.hammarby, "_DSC0003.jpg")
    );
    app.press(Key::PageDown);
    assert_eq!(app.cursor_path(), in_folder(&shoots.aik, "_DSC0002.jpg"));
    app.press(Key::PageUp);
    assert_eq!(
        app.cursor_path(),
        in_folder(&shoots.degerfors, "DIF_ORG_01.jpg")
    );
    app.put_cursor_on(&shoots.hammarby, "_DSC0003.jpg");
    app.click_view("Single");
    app.press(Key::Left);
    assert_eq!(
        app.cursor_path(),
        in_folder(&shoots.degerfors, "DIF_ORG_01.jpg")
    );
}

#[test]
fn the_same_file_name_in_two_folders_is_marked_renamed_and_selected_on_its_own() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, Mods::default());
    app.click_folder(&shoots.hammarby, command());
    let aik_photo = in_folder(&shoots.aik, "_DSC0001.jpg");
    let hammarby_photo = in_folder(&shoots.hammarby, "_DSC0001.jpg");
    let untouched = std::fs::read(&hammarby_photo).unwrap();

    app.put_cursor_on(&shoots.aik, "_DSC0001.jpg");
    app.type_text("3");
    app.runtime
        .update(|state, _| state.metadata.wait_for_saves());

    let hammarby_index = app.index_of(&shoots.hammarby, "_DSC0001.jpg");
    let aik_index = app.index_of(&shoots.aik, "_DSC0001.jpg");
    assert_eq!(app.state().photos.records()[aik_index].rating.stars(), 3);
    assert_eq!(
        app.state().photos.records()[hammarby_index].rating.stars(),
        0
    );
    assert_eq!(std::fs::read(&hammarby_photo).unwrap(), untouched);
    assert_eq!(app.selected(), [aik_index]);

    app.runtime.update(|state, transaction| {
        state.apply(Action::RenameSelection, transaction);
        *state.rename_template_mut().unwrap() = TextEdit::new("renamed");
        state.apply_rename();
    });
    app.wait_for_the_file_operation();

    assert!(in_folder(&shoots.aik, "renamed.jpg").exists());
    assert!(!aik_photo.exists());
    assert!(hammarby_photo.exists());
    assert_eq!(
        app.state().photos.records()[hammarby_index].path,
        hammarby_photo,
        "the other folder's photo keeps its name"
    );
}

#[test]
fn f5_refreshes_every_folder_in_the_view() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());
    for folder in [&shoots.aik, &shoots.degerfors] {
        let photo = jpeg_taken_with("NIKON Z 6", "2026:11:29 15:01:00", 1);
        std::fs::write(folder.path().join("late.jpg"), photo).unwrap();
    }

    app.press(Key::Function(5));
    app.wait_until("the refresh", |state| state.photos.photo_count() == 5);

    let paths = app.visible_paths();
    assert!(paths.contains(&in_folder(&shoots.aik, "late.jpg")));
    assert!(paths.contains(&in_folder(&shoots.degerfors, "late.jpg")));
}

#[test]
fn a_set_of_folders_returns_with_its_cursor_after_switching_away_and_after_a_restart() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());
    app.put_cursor_on(&shoots.aik, "_DSC0002.jpg");
    let set = canonical_paths(&[&shoots.aik, &shoots.degerfors]);

    app.click_folder(&shoots.hammarby, Mods::default());
    app.click_folder(&shoots.aik, Mods::default());
    app.click_folder(&shoots.degerfors, command());
    assert_eq!(app.viewed(), set);
    app.wait_until("the restored view", |state| {
        !state.browsing.is_waiting_to_restore_a_view()
    });
    assert_eq!(app.cursor_path(), in_folder(&shoots.aik, "_DSC0002.jpg"));

    app.runtime
        .update(|state, _| state.remember_and_save_the_folder_views());
    let reopened = restart(app);

    assert_eq!(reopened.viewed(), set);
    assert_eq!(
        reopened.cursor_path(),
        in_folder(&shoots.aik, "_DSC0002.jpg")
    );
}

#[test]
fn control_tab_treats_a_set_of_folders_as_one_entry() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());
    app.click_folder(&shoots.hammarby, Mods::default());

    app.switch_with_control_tab();

    assert_eq!(
        app.viewed(),
        canonical_paths(&[&shoots.aik, &shoots.degerfors])
    );
    let first_card = &app.state().folder_list.switcher_cards()[0];
    assert_eq!(
        first_card.folders,
        ViewedFolders::one(&canonical(shoots.hammarby.path()))
    );
}

#[test]
fn all_shows_only_with_two_or_more_folders() {
    let lone = shoot(&[("a.jpg", "01")]);
    let mut app = open(&lone);
    let second = shoot(&[("b.jpg", "02")]);
    assert!(!app.shows("folder-all"));

    app.view_in_turn(&[&second]);

    assert!(app.shows("folder-all"));
}

#[test]
fn all_views_every_folder_and_a_modified_click_on_it_is_a_plain_click() {
    let (_shoots, mut app) = three_shoots();

    app.click("folder-all");
    app.wait_for_the_capture_facts();

    assert!(app.state().folder.shows_all);
    assert_eq!(app.state().photos.image_count(), 5);
    assert_eq!(app.state().folder.name, "All");
    assert!(app.shows_text("5 photos · 3 folders · 0 tagged · 1 selected"));
    app.click_holding("folder-all", command());
    app.click_holding("folder-all", shift());
    assert!(app.state().folder.shows_all);
    assert_eq!(app.state().photos.image_count(), 5);
}

#[test]
fn all_picks_up_a_newly_opened_folder() {
    let (_shoots, mut app) = three_shoots();
    app.click("folder-all");
    app.wait_for_the_capture_facts();
    let joining = shoot(&[("new.jpg", "09")]);

    app.runtime.update(|state, transaction| {
        state.open_folder(joining.path(), transaction);
    });
    app.wait_for_the_capture_facts();

    assert!(app.state().folder.shows_all);
    assert_eq!(app.state().photos.image_count(), 6);
    assert!(app.state().folder.holds(&canonical(joining.path())));
}

impl Harness {
    fn view_all(&mut self) {
        self.click("folder-all");
        self.wait_for_the_capture_facts();
    }

    fn open_the_menu_of(&mut self, key: &str) {
        let (x, y) = self.position(key);
        self.runtime.secondary_down(x, y);
        self.runtime.secondary_up(x, y);
        self.settle();
    }

    fn asks_to_close_all(&self) -> bool {
        matches!(self.state().overlay.top, Overlay::ConfirmCloseAll)
            && self.shows("close-all-sheet")
    }

    fn keeps_all_three_folders_in_view(&self) -> bool {
        matches!(self.state().overlay.top, Overlay::None)
            && self.state().folder_list.rows().len() == 3
            && self.state().folder.shows_all
            && self.state().photos.image_count() == 5
    }
}

#[test]
fn the_close_button_on_all_asks_first_and_cancel_or_escape_keep_every_folder() {
    let (_shoots, mut app) = three_shoots();
    app.view_all();
    assert!(app.shows("close-folder-all"));

    app.click("close-folder-all");
    assert!(app.asks_to_close_all());
    assert!(app.shows_text("Close all"));
    assert!(app.shows_text("3 folders"));
    app.click("cancel-close-all");
    assert!(app.keeps_all_three_folders_in_view());

    app.middle_click("folder-all");
    assert!(app.asks_to_close_all());
    app.press(Key::Escape);
    assert!(app.keeps_all_three_folders_in_view());
}

#[test]
fn confirming_close_all_empties_the_list_and_leaves_the_folders_on_disk() {
    let (shoots, mut app) = three_shoots();
    app.view_all();

    app.open_the_menu_of("folder-all");
    app.click("folder-menu-close-all");
    assert!(app.asks_to_close_all());
    app.press(Key::Enter);
    app.settle();

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(app.state().folder_list.rows().is_empty());
    assert_eq!(app.state().photos.image_count(), 0);
    assert!(!app.shows("folder-all"));
    assert!(shoots.aik.path().join("_DSC0001.jpg").is_file());
    assert!(shoots.hammarby.path().join("_DSC0003.jpg").is_file());
}

#[test]
fn command_w_on_all_asks_before_closing_every_folder() {
    let (_shoots, mut app) = three_shoots();
    app.view_all();

    app.command_key('w');
    assert!(app.asks_to_close_all());
    app.click("confirm-close-all");
    app.settle();

    assert!(app.state().folder_list.rows().is_empty());
    assert_eq!(app.state().photos.image_count(), 0);
}

#[test]
fn a_folder_reopened_after_close_all_returns_to_its_saved_place() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, Mods::default());
    app.put_cursor_on(&shoots.aik, "_DSC0002.jpg");
    app.view_all();
    app.command_key('w');
    app.press(Key::Enter);
    app.settle();

    app.view_in_turn(&[&shoots.aik]);
    app.wait_until("the restored view", |state| {
        !state.browsing.is_waiting_to_restore_a_view()
    });

    assert_eq!(app.cursor_path(), in_folder(&shoots.aik, "_DSC0002.jpg"));
}

#[test]
fn closing_one_folder_of_the_view_keeps_the_rest_in_view() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.aik, command());
    app.click_folder(&shoots.hammarby, command());

    let close = format!("close-{}", app.row_of(&shoots.aik));
    app.click(&close);
    app.wait_for_the_capture_facts();

    assert_eq!(
        app.viewed(),
        canonical_paths(&[&shoots.hammarby, &shoots.degerfors])
    );
    assert!(
        !app.state()
            .folder_list
            .history
            .lists_folder(&canonical(shoots.aik.path()))
    );
}

#[test]
fn command_w_closes_every_folder_in_the_view_and_opens_the_one_viewed_before() {
    let (shoots, mut app) = three_shoots();
    app.click_folder(&shoots.hammarby, Mods::default());
    app.click_folder(&shoots.aik, Mods::default());
    app.click_folder(&shoots.degerfors, command());

    app.command_key('w');
    app.wait_for_the_capture_facts();

    assert_eq!(app.viewed(), canonical_paths(&[&shoots.hammarby]));
    let listed: Vec<PathBuf> = (app.state().folder_list.rows().iter())
        .map(|row| row.path.clone())
        .collect();
    assert_eq!(listed, [canonical(shoots.hammarby.path())]);
    assert!(!app.shows("folder-all"));
}

#[test]
fn all_is_remembered_across_a_restart() {
    let (_shoots, mut app) = three_shoots();
    app.click("folder-all");
    app.wait_for_the_capture_facts();

    let reopened = restart(app);

    assert!(reopened.state().folder.shows_all);
    assert_eq!(reopened.state().photos.image_count(), 5);
}

fn photos_taken_in_reverse_name_order(count: usize, first_minute: usize) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..count {
        let second = (first_minute + count - number) * 2;
        let taken = format!("2026:11:29 15:{:02}:{:02}", second / 60, second % 60);
        let photo = jpeg_taken_with("NIKON Z 6", &taken, 1);
        std::fs::write(folder.path().join(format!("p{number:03}.jpg")), photo).unwrap();
    }
    folder
}

#[test]
fn returning_to_a_set_of_folders_shows_its_final_order_from_the_first_frame() {
    let first = photos_taken_in_reverse_name_order(40, 0);
    let second = photos_taken_in_reverse_name_order(40, 1);
    let elsewhere = shoot(&[("away.jpg", "01")]);
    let mut app = open(&first);
    app.view_in_turn(&[&second, &elsewhere]);
    app.click_folder(&first, Mods::default());
    app.click_folder(&second, command());
    let set = ViewedFolders::These(crate::folder_identity::FolderSet::of(canonical_paths(&[
        &first, &second,
    ])));
    let settled = app.visible_paths();
    app.click_folder(&elsewhere, Mods::default());

    app.runtime.update(|state, _| state.facts_gate.hold());
    app.runtime
        .update(|state, transaction| state.open_view(&set, transaction));
    app.settle();
    let first_frame = app.visible_paths();
    app.runtime.update(|state, _| state.facts_gate.release());

    assert_eq!(first_frame, settled);
}
