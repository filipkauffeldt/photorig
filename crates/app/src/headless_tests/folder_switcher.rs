use rune::PhysicalKeyCode;

use super::*;
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::state::{Overlay, canonical};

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
        self.state().overlay == Overlay::FolderSwitcher
    }

    fn view_together(&mut self, folders: &[&TempDir]) {
        let together = ViewedFolders::These(FolderSet::of(canonical_paths(folders)));
        self.runtime.update(|state, transaction| {
            state.open_view(&together, transaction);
        });
        self.settle();
    }

    fn switcher_cards(&self) -> Vec<ViewedFolders> {
        (self.state().folder_switcher.cards.iter())
            .map(|card| card.folders.clone())
            .collect()
    }

    fn selected_card(&self) -> ViewedFolders {
        let switcher = &self.state().folder_switcher;
        switcher.cards[switcher.selected].folders.clone()
    }

    fn remove_card(&mut self, position: usize) {
        self.click(&format!("remove-switch-folder{position}"));
    }

    fn switcher_folders(&self) -> Vec<PathBuf> {
        self.state()
            .folder_switcher
            .cards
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
    assert_eq!(app.state().folder_switcher.selected, 1);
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
        app.state().folder_switcher.selected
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
    let listed_before = app.state().recent_folders.clone();

    app.tap_control_tab();

    assert_eq!(app.state().recent_folders, listed_before);
}

#[test]
fn keys_do_not_reach_the_photos_behind_the_switcher() {
    let (_folders, mut app) = opened_a_then_b_then_c();
    app.control_tab();

    app.type_text("t");

    assert!(app.switcher_is_open());
    assert!(!app.state().records[0].tagged);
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
    assert!(app.state().settings.panels.sidebar);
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

    app.control_tab();

    let [left, ..] = rect_of(&app, "switch-folder0");
    let [last_left, _, last_width, _] = rect_of(&app, "switch-folder7");
    let [_, _, mosaic_width, mosaic_height] = rect_of(&app, "mosaic7");
    assert!(left > 0.0 && last_left + last_width < SIZE.0);
    assert!(mosaic_height > mosaic_width / 2.0);
}

#[test]
fn control_tab_reaches_every_folder_and_scrolls_to_the_selected_card() {
    let folders: Vec<TempDir> = (0..30).map(|_| photo_folder(PHOTOS)).collect();
    let mut app = open(&folders[0]);
    app.open_in_turn(&folders[1..].iter().collect::<Vec<_>>());
    app.hold_control();
    app.control_tab();

    for _ in 2..30 {
        app.control_tab();
    }

    let most_recent_first: Vec<&TempDir> = folders.iter().rev().collect();
    assert_eq!(app.switcher_folders(), canonical_paths(&most_recent_first));
    assert_eq!(app.state().folder_switcher.selected, 29);
    let [panel_left, _, panel_width, _] = rect_of(&app, "folder-switcher");
    let [card_left, _, card_width, _] = rect_of(&app, "switch-folder29");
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
            .settings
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
