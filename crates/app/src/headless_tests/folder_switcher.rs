use std::sync::Arc;

use photorig_core::Action;
use rune::{Chord, PhysicalKeyCode};

use super::*;
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::loader::Loader;
use crate::settings::SwitcherLimit;
use crate::state::{Overlay, SwitcherCard, canonical};

const PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
];

struct Folders {
    a: TempDir,
    b: TempDir,
    c: TempDir,
}

fn opened_a_then_b_then_c() -> (Folders, Harness) {
    let folders = Folders {
        a: photo_folder(PHOTOS),
        b: photo_folder(PHOTOS),
        c: photo_folder(PHOTOS),
    };
    let mut app = open(&folders.a);
    app.open_in_turn(&[&folders.b, &folders.c]);
    (folders, app)
}

fn control() -> Mods {
    Mods {
        ctrl: true,
        cmd: !cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

fn control_shift() -> Mods {
    Mods {
        shift: true,
        ..control()
    }
}

impl Harness {
    fn open_in_turn(&mut self, folders: &[&TempDir]) {
        for folder in folders {
            self.runtime.update(|state, transaction| {
                state.open_folder(folder.path(), transaction);
            });
            self.settle();
        }
    }

    fn physical_modifier(&mut self, key: PhysicalKeyCode, mods: Mods, pressed: bool) {
        self.runtime.physical_input(PhysicalInput::Key {
            key,
            mods,
            pressed,
            repeat: false,
            text: None,
            consumed_mods: Mods::default(),
        });
        self.settle();
    }

    fn hold_control(&mut self) {
        self.physical_modifier(PhysicalKeyCode::ControlLeft, Mods::default(), true);
    }

    fn release_control(&mut self) {
        self.physical_modifier(PhysicalKeyCode::ControlLeft, control(), false);
    }

    fn control_tab(&mut self) {
        self.key_with(Key::Tab, control());
    }

    fn control_shift_tab(&mut self) {
        self.key_with(Key::Tab, control_shift());
    }

    fn tap_control_tab(&mut self) {
        self.hold_control();
        self.control_tab();
        self.release_control();
    }

    fn shows_open(&self, folder: &TempDir) -> bool {
        self.state().folder.path == Some(canonical(folder.path()))
    }

    fn switcher_is_open(&self) -> bool {
        matches!(self.state().overlay.top, Overlay::FolderSwitcher)
    }

    fn view_together(&mut self, folders: &[&TempDir]) {
        let together = ViewedFolders::These(FolderSet::of(canonical_paths(folders)));
        self.runtime.update(|state, transaction| {
            state.open_view(&together, transaction);
        });
        self.settle();
    }

    fn switcher_cards(&self) -> Vec<ViewedFolders> {
        (self.state().folder_list.switcher_cards().iter())
            .map(|card| card.folders.clone())
            .collect()
    }

    fn selected_card(&self) -> ViewedFolders {
        let selected = self.state().folder_list.switcher_selected();
        self.state().folder_list.switcher_cards()[selected]
            .folders
            .clone()
    }

    fn remove_card(&mut self, position: usize) {
        self.click(&format!("remove-switch-folder{position}"));
    }

    fn switcher_folders(&self) -> Vec<PathBuf> {
        self.state()
            .folder_list
            .switcher_cards()
            .iter()
            .filter_map(|card| Some(card.folders.single()?.to_owned()))
            .collect()
    }
}

fn canonical_paths(folders: &[&TempDir]) -> Vec<PathBuf> {
    folders
        .iter()
        .map(|folder| canonical(folder.path()))
        .collect()
}

#[test]
fn control_tab_shows_the_folders_most_recently_opened_first_with_the_previous_one_selected() {
    let (folders, mut app) = opened_a_then_b_then_c();

    app.hold_control();
    app.control_tab();

    assert!(app.switcher_is_open());
    assert_eq!(
        app.switcher_folders(),
        canonical_paths(&[&folders.c, &folders.b, &folders.a])
    );
    assert_eq!(app.state().folder_list.switcher_selected(), 1);
    assert!(app.shows("switch-folder2") && !app.shows("switch-folder3"));
    assert!(app.shows_open(&folders.c));
}

#[test]
fn releasing_control_after_one_tab_opens_the_previous_folder_and_a_second_tap_returns() {
    let (folders, mut app) = opened_a_then_b_then_c();

    app.tap_control_tab();

    assert!(!app.switcher_is_open());
    assert!(app.shows_open(&folders.b));

    app.tap_control_tab();

    assert!(app.shows_open(&folders.c));
}

#[test]
fn a_second_tab_while_control_is_held_reaches_the_folder_before_that() {
    let (folders, mut app) = opened_a_then_b_then_c();

    app.hold_control();
    app.control_tab();
    app.control_tab();
    app.release_control();

    assert!(app.shows_open(&folders.a));
}

#[test]
fn control_shift_tab_wraps_to_the_folder_opened_longest_ago() {
    let (folders, mut app) = opened_a_then_b_then_c();

    app.hold_control();
    app.control_shift_tab();
    app.release_control();

    assert!(app.shows_open(&folders.a));
}

#[test]
fn tab_and_shift_tab_walk_the_cards_and_wrap_around() {
    let (_folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_tab();

    let selected_after = |app: &mut Harness, mods: Mods| {
        app.key_with(Key::Tab, mods);
        app.state().folder_list.switcher_selected()
    };

    assert_eq!(selected_after(&mut app, control()), 2);
    assert_eq!(selected_after(&mut app, control()), 0);
    assert_eq!(selected_after(&mut app, control_shift()), 2);
    assert_eq!(selected_after(&mut app, control_shift()), 1);
}

#[test]
fn releasing_shift_while_control_is_held_keeps_the_switcher_open() {
    let (_folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.physical_modifier(PhysicalKeyCode::ShiftLeft, control(), true);
    app.control_shift_tab();

    app.physical_modifier(PhysicalKeyCode::ShiftLeft, control_shift(), false);

    assert!(app.switcher_is_open());
}

#[test]
fn escape_closes_the_switcher_without_switching() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_tab();

    app.key_with(Key::Escape, control());
    app.release_control();

    assert!(!app.switcher_is_open());
    assert!(app.shows_open(&folders.c));
}

#[test]
fn enter_opens_the_selected_folder() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.control_tab();

    app.press(Key::Enter);

    assert!(!app.switcher_is_open());
    assert!(app.shows_open(&folders.b));
}

#[test]
fn clicking_a_card_opens_its_folder() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_tab();

    app.click("switch-folder2");

    assert!(!app.switcher_is_open());
    assert!(app.shows_open(&folders.a));
}

#[test]
fn switching_leaves_the_sidebar_list_in_its_order() {
    let (_folders, mut app) = opened_a_then_b_then_c();
    let listed_paths = |app: &Harness| -> Vec<PathBuf> {
        let rows = app.state().folder_list.rows();
        rows.iter().map(|row| row.path.clone()).collect()
    };
    let listed_before = listed_paths(&app);

    app.tap_control_tab();

    assert_eq!(listed_paths(&app), listed_before);
}

#[test]
fn keys_do_not_reach_the_photos_behind_the_switcher() {
    let (_folders, mut app) = opened_a_then_b_then_c();
    app.control_tab();

    app.type_text("t");

    assert!(app.switcher_is_open());
    assert!(!app.state().photos.records()[0].tagged);
}

#[test]
fn control_tab_switches_from_inside_a_text_field() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.command_key('f');

    app.tap_control_tab();

    assert!(app.shows_open(&folders.b));
}

#[test]
fn a_deleted_folder_is_left_out() {
    let (folders, mut app) = opened_a_then_b_then_c();
    let Folders { a, b, c } = folders;
    drop(b);

    app.hold_control();
    app.control_tab();

    assert_eq!(app.switcher_folders(), canonical_paths(&[&c, &a]));
    app.release_control();
    assert!(app.shows_open(&a));
}

#[test]
fn control_tab_does_nothing_with_a_single_folder() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);

    app.tap_control_tab();

    assert!(!app.switcher_is_open());
    assert!(app.shows_open(&folder));
    assert!(app.state().window.panels.sidebar);
}

#[test]
fn the_order_of_opening_survives_a_restart() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.open_in_turn(&[&folders.a]);

    let mut restarted = restart(app);
    restarted.hold_control();
    restarted.control_tab();

    assert_eq!(
        restarted.switcher_folders(),
        canonical_paths(&[&folders.a, &folders.c, &folders.b])
    );
    restarted.release_control();
    assert!(restarted.shows_open(&folders.c));
}

#[test]
fn eight_cards_with_their_mosaics_fit_inside_the_window() {
    let folders: Vec<TempDir> = (0..8).map(|_| photo_folder(PHOTOS)).collect();
    let mut app = open(&folders[0]);
    app.open_in_turn(&folders[1..].iter().collect::<Vec<_>>());
    app.limit_the_switcher_to(limit(10));

    app.control_tab();

    let [left, ..] = rect_of(&app, "switch-folder0");
    let [last_left, _, last_width, _] = rect_of(&app, "switch-folder7");
    let [_, _, mosaic_width, mosaic_height] = rect_of(&app, "mosaic7");
    assert!(left > 0.0 && last_left + last_width < SIZE.0);
    assert!(mosaic_height > mosaic_width / 2.0);
}

#[test]
fn control_tab_reaches_every_card_and_all_of_them_stay_inside_the_panel() {
    let folders: Vec<TempDir> = (0..10).map(|_| photo_folder(PHOTOS)).collect();
    let mut app = open(&folders[0]);
    app.open_in_turn(&folders[1..].iter().collect::<Vec<_>>());
    app.limit_the_switcher_to(limit(10));
    app.hold_control();
    app.control_tab();

    for _ in 2..10 {
        app.control_tab();
    }

    let most_recent_first: Vec<&TempDir> = folders.iter().rev().collect();
    assert_eq!(app.switcher_folders(), canonical_paths(&most_recent_first));
    assert_eq!(app.state().folder_list.switcher_selected(), 9);
    let [panel_left, _, panel_width, _] = rect_of(&app, "folder-switcher");
    let [card_left, _, card_width, _] = rect_of(&app, "switch-folder9");
    assert!(card_left >= panel_left && card_left + card_width <= panel_left + panel_width);
    app.release_control();
    assert!(app.shows_open(&folders[0]));
}

fn one(folder: &TempDir) -> ViewedFolders {
    ViewedFolders::one(&canonical(folder.path()))
}

fn together(folders: &[&TempDir]) -> ViewedFolders {
    ViewedFolders::These(FolderSet::of(canonical_paths(folders)))
}

fn viewed_a_and_b_together_then_opened_c() -> (Folders, Harness) {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.view_together(&[&folders.a, &folders.b]);
    app.open_in_turn(&[&folders.c]);
    (folders, app)
}

#[test]
fn the_cross_removes_a_set_then_a_folder_and_the_selection_moves_on() {
    let (folders, mut app) = viewed_a_and_b_together_then_opened_c();
    app.hold_control();
    app.control_tab();
    assert_eq!(
        app.switcher_cards(),
        [
            one(&folders.c),
            together(&[&folders.a, &folders.b]),
            one(&folders.b),
            one(&folders.a)
        ]
    );

    app.remove_card(1);

    assert!(app.switcher_is_open());
    assert_eq!(
        app.switcher_cards(),
        [one(&folders.c), one(&folders.b), one(&folders.a)]
    );
    assert_eq!(app.selected_card(), one(&folders.b));

    app.control_tab();
    app.remove_card(2);

    assert!(app.switcher_is_open());
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.b)]);
    assert_eq!(app.selected_card(), one(&folders.b));
}

#[test]
fn clicking_the_cross_does_not_switch_folders() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.control_tab();

    app.remove_card(1);

    assert!(app.switcher_is_open());
    assert!(app.shows_open(&folders.c));
    assert!(
        app.state()
            .folder_list
            .history
            .lists_folder(&canonical(folders.b.path()))
    );
}

#[test]
fn a_removed_set_comes_back_when_the_same_folders_are_viewed_together() {
    let (folders, mut app) = viewed_a_and_b_together_then_opened_c();
    app.control_tab();
    app.remove_card(1);
    app.press(Key::Escape);

    app.view_together(&[&folders.b, &folders.a]);
    app.open_in_turn(&[&folders.c]);
    app.control_tab();

    assert!(
        app.switcher_cards()
            .contains(&together(&[&folders.a, &folders.b]))
    );
}

#[test]
fn a_removed_folder_comes_back_when_it_is_opened() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.control_tab();
    app.remove_card(1);
    app.press(Key::Escape);
    app.control_tab();
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.a)]);
    app.press(Key::Escape);

    app.open_in_turn(&[&folders.b]);
    app.control_tab();

    assert_eq!(
        app.switcher_cards(),
        [one(&folders.b), one(&folders.c), one(&folders.a)]
    );
}

#[test]
fn delete_removes_the_selected_card_like_the_cross() {
    let (folders, mut app) = viewed_a_and_b_together_then_opened_c();
    app.hold_control();
    app.control_tab();

    app.key_with(Key::Delete, control());

    assert!(app.switcher_is_open());
    assert_eq!(
        app.switcher_cards(),
        [one(&folders.c), one(&folders.b), one(&folders.a)]
    );
    assert_eq!(app.selected_card(), one(&folders.b));
    assert!(app.shows_open(&folders.c));
}

#[test]
fn the_open_folders_card_has_no_cross_and_delete_leaves_it() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.control_tab();
    assert!(!app.shows("remove-switch-folder0"));
    assert!(app.shows("remove-switch-folder1"));

    app.control_shift_tab();
    app.press(Key::Delete);

    assert_eq!(
        app.switcher_cards(),
        [one(&folders.c), one(&folders.b), one(&folders.a)]
    );
}

#[test]
fn removals_survive_a_restart() {
    let (folders, mut app) = viewed_a_and_b_together_then_opened_c();
    app.control_tab();
    app.remove_card(1);
    app.remove_card(1);

    let mut restarted = restart(app);
    restarted.control_tab();

    assert_eq!(
        restarted.switcher_cards(),
        [one(&folders.c), one(&folders.a)]
    );
}

impl Harness {
    fn decode_on_worker_threads(&mut self) {
        self.runtime.update(|state, _| {
            state.loader = Arc::new(Loader::new(Vec::new().into(), false));
        });
    }

    fn view(&mut self, viewed: &ViewedFolders) {
        self.runtime.update(|state, transaction| {
            state.open_view(viewed, transaction);
        });
        self.wait_for_the_capture_facts();
    }

    fn step_watching_each_frame(&mut self, mods: Mods, every_frame: impl Fn(&State) -> bool) {
        self.runtime.key(KeyEvent {
            key: Key::Tab,
            mods,
        });
        assert!(every_frame(self.state()), "after the step");
        for frame in 0..3 {
            self.runtime.frame(1.0 / 60.0);
            assert!(every_frame(self.state()), "frame {frame} after the step");
        }
    }
}

const PHOTOS_IN_A_CROWDED_FOLDER: usize = 300;

fn crowded_photo_folder() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for number in 0..PHOTOS_IN_A_CROWDED_FOLDER {
        let capture_time = format!("2026:12:01 10:{:02}:{:02}", number / 60, number % 60);
        let jpeg = jpeg_taken_with("NIKON Z 6", &capture_time, 1);
        std::fs::write(folder.path().join(format!("{number:03}.jpg")), jpeg).unwrap();
    }
    folder
}

fn shows_its_photos(card: &SwitcherCard) -> bool {
    card.tiles
        .as_ref()
        .is_some_and(|tiles| tiles.iter().all(|tile| tile.size() != (0, 0)))
}

fn every_card_shows_its_photos(state: &State) -> bool {
    state
        .folder_list
        .switcher_cards()
        .iter()
        .all(shows_its_photos)
}

#[test]
fn card_mosaics_stay_shown_while_the_selection_moves_back_and_forth() {
    let folders = Folders {
        a: crowded_photo_folder(),
        b: crowded_photo_folder(),
        c: crowded_photo_folder(),
    };
    let mut app = open(&folders.a);
    app.decode_on_worker_threads();
    app.open_in_turn(&[&folders.b, &folders.c]);
    app.view(&together(&[&folders.a, &folders.b]));
    app.view(&ViewedFolders::All);
    app.view(&one(&folders.c));
    app.hold_control();
    app.control_tab();
    assert_eq!(app.switcher_cards().len(), 5);
    app.wait_until("every card's photos", every_card_shows_its_photos);

    for mods in [
        control(),
        control(),
        control_shift(),
        control(),
        control_shift(),
    ] {
        app.step_watching_each_frame(mods, every_card_shows_its_photos);
    }
}

impl Harness {
    fn press_close_folder(&mut self) {
        self.command_key('w');
    }

    fn lists(&self, folder: &TempDir) -> bool {
        self.state()
            .folder_list
            .history
            .lists_folder(&canonical(folder.path()))
    }

    fn rebind_close_folder_to(&mut self, chord: &str) {
        let chord = Chord::parse(chord).expect("a valid chord");
        self.runtime.update(|state, _| {
            state.keys = state.keys.rebound(Action::CloseFolder, chord);
        });
    }
}

#[test]
fn control_w_removes_the_highlighted_card_and_leaves_its_folder_open() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_tab();

    app.press_close_folder();

    assert!(app.switcher_is_open());
    assert!(app.lists(&folders.b));
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.a)]);
    assert_eq!(app.selected_card(), one(&folders.a));
    app.release_control();
    assert!(app.shows_open(&folders.a));
}

#[test]
fn control_w_on_the_last_card_moves_the_selection_to_the_one_before() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_shift_tab();

    app.press_close_folder();

    assert!(app.lists(&folders.a));
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.b)]);
    assert_eq!(app.selected_card(), one(&folders.b));
}

#[test]
fn control_w_removes_a_highlighted_set_and_leaves_its_folders_open() {
    let (folders, mut app) = viewed_a_and_b_together_then_opened_c();
    app.hold_control();
    app.control_tab();
    assert_eq!(app.selected_card(), together(&[&folders.a, &folders.b]));

    app.press_close_folder();

    assert!(app.lists(&folders.a) && app.lists(&folders.b));
    assert_eq!(
        app.switcher_cards(),
        [one(&folders.c), one(&folders.b), one(&folders.a)]
    );
    assert!(app.shows_open(&folders.c));
}

#[test]
fn control_w_leaves_the_open_views_card() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_tab();
    app.control_shift_tab();
    assert_eq!(app.selected_card(), one(&folders.c));

    app.press_close_folder();

    assert!(app.lists(&folders.c));
    assert!(app.shows_open(&folders.c));
    assert_eq!(
        app.switcher_cards(),
        [one(&folders.c), one(&folders.b), one(&folders.a)]
    );
}

#[test]
fn control_w_on_the_all_card_removes_it_and_closes_nothing() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.view(&ViewedFolders::All);
    app.view(&one(&folders.c));
    app.hold_control();
    app.control_tab();
    assert_eq!(app.selected_card(), ViewedFolders::All);

    app.press_close_folder();

    assert!(app.switcher_is_open());
    assert!(!app.switcher_cards().contains(&ViewedFolders::All));
    assert!(app.lists(&folders.a) && app.lists(&folders.b) && app.lists(&folders.c));
}

#[test]
fn a_rebound_close_folder_key_removes_the_highlighted_card() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.rebind_close_folder_to("mod+j");
    app.hold_control();
    app.control_tab();

    app.command_key('j');

    assert!(app.lists(&folders.b));
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.a)]);
}

fn opened_in_turn(count: usize) -> (Vec<TempDir>, Harness) {
    let folders: Vec<TempDir> = (0..count).map(|_| photo_folder(PHOTOS)).collect();
    let mut app = open(&folders[0]);
    let rest: Vec<&TempDir> = folders[1..].iter().collect();
    app.open_in_turn(&rest);
    (folders, app)
}

fn most_recent_first(folders: &[TempDir]) -> Vec<ViewedFolders> {
    folders.iter().rev().map(one).collect()
}

fn limit(views: usize) -> SwitcherLimit {
    SwitcherLimit::new(views).unwrap()
}

impl Harness {
    fn limit_the_switcher_to(&mut self, limit: SwitcherLimit) {
        self.runtime
            .update(|state, _| state.limit_the_switcher(limit));
        self.settle();
    }
}

#[test]
fn the_switcher_shows_only_the_five_most_recent_views_by_default() {
    let (folders, mut app) = opened_in_turn(7);

    app.control_tab();

    assert_eq!(app.switcher_cards(), most_recent_first(&folders)[..5]);
}

#[test]
fn folders_pushed_out_of_the_switcher_stay_open_in_the_sidebar() {
    let (folders, mut app) = opened_in_turn(7);

    app.control_tab();

    assert!(!app.switcher_cards().contains(&one(&folders[0])));
    assert!(app.state().folder_list.rows().len() >= 7);
}

#[test]
fn a_higher_setting_shows_more_views() {
    let (folders, mut app) = opened_in_turn(9);
    app.limit_the_switcher_to(limit(8));

    app.control_tab();

    assert_eq!(app.switcher_cards(), most_recent_first(&folders)[..8]);
}

#[test]
fn a_lower_setting_shows_fewer_views() {
    let (folders, mut app) = opened_in_turn(7);
    app.limit_the_switcher_to(limit(3));

    app.control_tab();

    assert_eq!(app.switcher_cards(), most_recent_first(&folders)[..3]);
}

#[test]
fn ten_is_the_most_views_the_switcher_shows() {
    let (folders, mut app) = opened_in_turn(12);
    app.limit_the_switcher_to(limit(10));

    app.control_tab();

    assert_eq!(app.switcher_cards(), most_recent_first(&folders)[..10]);
}

#[test]
fn the_open_views_card_counts_toward_the_limit() {
    let (_folders, mut app) = opened_in_turn(7);

    app.control_tab();

    assert!(
        app.state()
            .folder
            .is_the_open_view(&app.state().folder_list.switcher_cards()[0])
    );
    assert_eq!(app.state().folder_list.switcher_cards().len(), 5);
}

#[test]
fn removing_a_card_lets_the_next_older_view_in_the_next_time_the_switcher_opens() {
    let (folders, mut app) = opened_in_turn(7);
    app.control_tab();

    app.remove_card(1);
    assert_eq!(app.state().folder_list.switcher_cards().len(), 4);
    app.press(Key::Escape);
    app.control_tab();

    let expected: Vec<ViewedFolders> = [6, 4, 3, 2, 1].map(|index| one(&folders[index])).into();
    assert_eq!(app.switcher_cards(), expected);
}

#[test]
fn control_w_lets_the_next_older_view_in_the_next_time_the_switcher_opens() {
    let (folders, mut app) = opened_in_turn(7);
    app.control_tab();

    app.command_key('w');
    app.press(Key::Escape);
    app.control_tab();

    assert!(app.switcher_cards().contains(&one(&folders[1])));
    assert!(!app.switcher_cards().contains(&one(&folders[5])));
}

#[test]
fn the_switcher_limit_survives_a_restart() {
    let (folders, mut app) = opened_in_turn(7);
    app.limit_the_switcher_to(limit(3));

    let mut restarted = restart(app);
    restarted.control_tab();

    assert_eq!(
        restarted.state().settings.general.folders_in_switcher,
        limit(3)
    );
    assert_eq!(restarted.state().folder_list.switcher_cards().len(), 3);
    drop(folders);
}

#[test]
fn a_settings_file_without_the_limit_loads_with_five() {
    let (folders, mut app) = opened_in_turn(7);
    app.runtime.update(|state, _| state.toggle_auto_advance());
    app.runtime.state.save_before_closing();
    let Harness { runtime, config } = app;
    drop(runtime);
    let settings_file = config.path().join("settings.toml");
    let saved = std::fs::read_to_string(&settings_file).unwrap();
    let without_the_limit: String = (saved.lines())
        .filter(|line| !line.starts_with("folders_in_switcher"))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_ne!(saved, without_the_limit);
    std::fs::write(&settings_file, without_the_limit).unwrap();

    let mut restarted = launch_with_config(Options::default(), config);
    restarted.wait_for_the_capture_facts();
    restarted.control_tab();

    assert_eq!(restarted.state().folder_list.switcher_cards().len(), 5);
    drop(folders);
}

fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    let [left, top, width, height] = inner;
    let [outer_left, outer_top, outer_width, outer_height] = outer;
    let slack = 0.5;
    left >= outer_left - slack
        && top >= outer_top - slack
        && left + width <= outer_left + outer_width + slack
        && top + height <= outer_top + outer_height + slack
}

fn window_rect(app: &Harness) -> [f32; 4] {
    let [width, height] = app.state().window.window_size();
    [0.0, 0.0, width, height]
}

fn every_card_is_inside_the_window(app: &Harness) -> bool {
    let window = window_rect(app);
    (0..app.state().folder_list.switcher_cards().len())
        .all(|position| inside(rect_of(app, &format!("switch-folder{position}")), window))
}

fn rows_of_cards(app: &Harness) -> usize {
    let mut tops: Vec<i32> = (0..app.state().folder_list.switcher_cards().len())
        .map(|position| rect_of(app, &format!("switch-folder{position}"))[1].round() as i32)
        .collect();
    tops.dedup();
    tops.len()
}

fn in_a_window_of(size: (f32, f32), folders: &[TempDir]) -> Harness {
    let options = Options {
        folder: Some(folders[0].path().to_owned()),
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), size);
    app.wait_for_the_capture_facts();
    app.open_in_turn(&folders[1..].iter().collect::<Vec<_>>());
    app.limit_the_switcher_to(limit(10));
    app
}

fn ten_folders() -> Vec<TempDir> {
    (0..10).map(|_| photo_folder(PHOTOS)).collect()
}

#[test]
fn ten_cards_fit_inside_a_normal_window_in_one_row() {
    let folders = ten_folders();
    let mut app = in_a_window_of(SIZE, &folders);

    app.control_tab();

    assert!(every_card_is_inside_the_window(&app));
    assert_eq!(rows_of_cards(&app), 1);
    assert!(inside(rect_of(&app, "folder-switcher"), window_rect(&app)));
}

#[test]
fn ten_cards_wrap_onto_more_rows_inside_a_small_window() {
    let folders = ten_folders();
    let mut app = in_a_window_of((640.0, 420.0), &folders);

    app.control_tab();

    assert!(every_card_is_inside_the_window(&app));
    assert!(rows_of_cards(&app) > 1);
    assert!(inside(rect_of(&app, "folder-switcher"), window_rect(&app)));
}

#[test]
fn the_cards_shrink_further_when_even_wrapped_rows_are_taller_than_the_window() {
    let folders = ten_folders();
    let mut app = in_a_window_of((640.0, 260.0), &folders);

    app.control_tab();

    assert!(every_card_is_inside_the_window(&app));
    assert!(inside(rect_of(&app, "folder-switcher"), window_rect(&app)));
}

#[test]
fn the_selection_ring_and_the_remove_cross_stay_inside_the_window_of_the_edge_cards() {
    let folders = ten_folders();
    let mut app = in_a_window_of((640.0, 420.0), &folders);
    app.hold_control();
    app.control_tab();
    app.control_shift_tab();
    app.control_shift_tab();

    let selected = app.state().folder_list.switcher_selected();

    assert_eq!(selected, 9);
    assert!(inside(
        rect_of(&app, &format!("remove-switch-folder{selected}")),
        window_rect(&app)
    ));
}

#[test]
fn the_switcher_does_not_scroll() {
    let folders = ten_folders();
    let mut app = in_a_window_of((640.0, 420.0), &folders);

    app.control_tab();

    let panel = (app.runtime.elements().into_iter())
        .find(|element| element.key.as_deref() == Some("folder-switcher"))
        .unwrap();
    let last_card = rect_of(&app, "switch-folder9");
    assert!(inside(last_card, panel.rect));
}

#[test]
fn the_cards_are_laid_out_as_the_fit_rule_says() {
    let folders = ten_folders();
    let mut app = in_a_window_of(SIZE, &folders);
    app.control_tab();
    let [width, height] = app.state().window.window_size();
    let fit = crate::switcher_fit::fit_switcher(
        10,
        crate::switcher_fit::Room {
            width: width - 32.0,
            height: height - 32.0,
        },
        crate::switcher_fit::FitRules::overview(),
    );

    let [_, _, card_width, card_height] = rect_of(&app, "switch-folder0");
    let [_, _, frame_width, frame_height] = rect_of(&app, "folder-switcher");

    let measured = [card_width, card_height, frame_width, frame_height];
    let computed = [
        fit.card_width(),
        fit.card_height(),
        fit.frame_width(),
        fit.frame_height(),
    ];
    for (measured, computed) in measured.into_iter().zip(computed) {
        assert!(
            (measured - computed).abs() < 1.5,
            "{measured:?} {computed:?}"
        );
    }
}

impl Harness {
    fn preview_views(&self) -> Vec<ViewedFolders> {
        let shown = self.state().overlay.settings_window();
        (shown.iter())
            .flat_map(|window| &window.switcher_preview)
            .map(|card| card.folders.clone())
            .collect()
    }

    fn preview_card_count(&self) -> usize {
        (0..12)
            .filter(|position| self.shows(&format!("preview-card{position}")))
            .count()
    }

    fn placeholder_count(&self) -> usize {
        (0..12)
            .filter(|position| self.shows(&format!("preview-placeholder{position}")))
            .count()
    }
}

#[test]
fn the_settings_preview_shows_the_views_the_switcher_would_show_in_the_same_order() {
    let (_folders, mut app) = opened_in_turn(7);
    app.limit_the_switcher_to(limit(4));

    app.open_display_settings();
    let in_the_preview = app.preview_views();
    app.press(Key::Escape);
    app.control_tab();

    assert_eq!(in_the_preview.len(), 4);
    assert_eq!(in_the_preview, app.switcher_cards());
    assert!(
        app.state()
            .folder
            .is_the_open_view(&app.state().folder_list.switcher_cards()[0])
    );
}

#[test]
fn the_settings_preview_draws_one_card_for_each_shown_view_and_follows_the_maximum() {
    let (_folders, mut app) = opened_in_turn(7);
    app.open_display_settings();
    assert_eq!(app.preview_card_count(), 5);

    app.runtime
        .update(|state, _| state.limit_the_switcher(limit(3)));
    app.settle();

    assert_eq!(app.preview_card_count(), 3);
    assert_eq!(app.placeholder_count(), 0);
}

#[test]
fn the_settings_preview_shows_as_many_grey_placeholders_as_the_maximum_when_there_are_no_views() {
    let mut app = synthetic(5);
    app.open_display_settings();
    assert_eq!(app.placeholder_count(), 5);

    app.runtime
        .update(|state, _| state.limit_the_switcher(limit(8)));
    app.settle();

    assert_eq!(app.placeholder_count(), 8);
    assert_eq!(app.preview_card_count(), 0);
}

#[test]
fn the_settings_preview_stays_inside_its_box_at_every_maximum() {
    let (_folders, mut app) = opened_in_turn(10);
    app.open_display_settings();

    for maximum in 2..=10 {
        app.runtime
            .update(|state, _| state.limit_the_switcher(limit(maximum)));
        app.settle();

        let frame = rect_of(&app, "switcher-preview-frame");
        let preview = rect_of(&app, "switcher-preview");
        assert!(inside(frame, preview), "{maximum}: {frame:?} {preview:?}");
        assert_eq!(app.preview_card_count(), maximum);
    }
}

#[test]
fn the_settings_preview_loads_nothing_while_settings_is_closed_or_on_another_tab() {
    let (_folders, mut app) = opened_in_turn(7);
    assert!(app.preview_views().is_empty());

    app.open_display_settings();
    assert!(!app.preview_views().is_empty());
    app.click(crate::state::SettingsTab::General.key());
    assert!(app.preview_views().is_empty());
    app.click(crate::state::SettingsTab::Display.key());
    assert!(!app.preview_views().is_empty());
    app.press(Key::Escape);
    app.press(Key::Escape);

    assert!(app.preview_views().is_empty());
}

#[test]
fn the_settings_preview_wraps_ten_cards_into_two_rows_that_keep_their_names() {
    let (_folders, mut app) = opened_in_turn(10);
    app.limit_the_switcher_to(limit(10));
    app.open_display_settings();

    let [_, first_top, first_width, _] = rect_of(&app, "preview-card0");
    let [_, second_row_top, ..] = rect_of(&app, "preview-card5");

    assert!(second_row_top > first_top);
    assert!(first_width >= crate::theme::size::SWITCHER_NARROWEST_NAMED_CARD);
    assert!(inside(
        rect_of(&app, "switcher-preview-frame"),
        rect_of(&app, "switcher-preview")
    ));
}
