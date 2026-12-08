use std::sync::Arc;

use photorig_core::Action;
use rune::{Chord, PhysicalKeyCode};

use super::*;
use crate::folder_identity::{FolderSet, ViewedFolders};
use crate::loader::Loader;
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
    state.folder_switcher.cards.iter().all(shows_its_photos)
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
    fn close_the_highlighted_view(&mut self) {
        self.command_key('w');
    }

    fn lists(&self, folder: &TempDir) -> bool {
        self.state()
            .settings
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
fn control_w_closes_the_highlighted_folder_and_the_selection_moves_to_the_next_card() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_tab();

    app.close_the_highlighted_view();

    assert!(app.switcher_is_open());
    assert!(!app.lists(&folders.b));
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.a)]);
    assert_eq!(app.selected_card(), one(&folders.a));
    assert!(app.shows_open(&folders.c));
    app.release_control();
    assert!(app.shows_open(&folders.a));
}

#[test]
fn closing_the_last_card_moves_the_selection_to_the_one_before() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_shift_tab();

    app.close_the_highlighted_view();

    assert!(app.switcher_is_open());
    assert!(!app.lists(&folders.a));
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.b)]);
    assert_eq!(app.selected_card(), one(&folders.b));
}

#[test]
fn control_w_closes_every_folder_of_a_highlighted_set() {
    let (folders, mut app) = viewed_a_and_b_together_then_opened_c();
    let d = photo_folder(PHOTOS);
    app.open_in_turn(&[&d, &folders.c]);
    app.hold_control();
    app.control_tab();
    app.control_tab();
    assert_eq!(app.selected_card(), together(&[&folders.a, &folders.b]));

    app.close_the_highlighted_view();

    assert!(app.switcher_is_open());
    assert!(!app.lists(&folders.a) && !app.lists(&folders.b));
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&d)]);
    assert_eq!(app.selected_card(), one(&d));
    assert!(app.shows_open(&folders.c));
}

#[test]
fn closing_the_current_view_opens_the_next_and_the_overview_shows_it_as_current() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.hold_control();
    app.control_tab();
    app.control_shift_tab();
    assert_eq!(app.selected_card(), one(&folders.c));

    app.close_the_highlighted_view();

    assert!(app.switcher_is_open());
    assert!(!app.lists(&folders.c));
    assert!(app.shows_open(&folders.b));
    assert_eq!(app.switcher_cards(), [one(&folders.b), one(&folders.a)]);
    assert_eq!(app.selected_card(), one(&folders.b));
    assert!(!app.shows("remove-switch-folder0") && app.shows("remove-switch-folder1"));
}

#[test]
fn control_w_on_the_all_card_asks_to_close_all() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.view(&ViewedFolders::All);
    app.view(&one(&folders.c));
    app.hold_control();
    app.control_tab();
    for _ in 0..12 {
        if app.selected_card() == ViewedFolders::All {
            break;
        }
        app.control_tab();
    }
    assert_eq!(app.selected_card(), ViewedFolders::All);

    app.close_the_highlighted_view();

    assert_eq!(app.state().overlay, Overlay::ConfirmCloseAll);
    assert!(app.shows("close-all-sheet"));
    assert!(app.lists(&folders.a) && app.lists(&folders.b) && app.lists(&folders.c));
}

#[test]
fn a_rebound_close_folder_key_closes_the_highlighted_view() {
    let (folders, mut app) = opened_a_then_b_then_c();
    app.rebind_close_folder_to("mod+j");
    app.hold_control();
    app.control_tab();

    app.command_key('j');

    assert!(app.switcher_is_open());
    assert!(!app.lists(&folders.b));
    assert_eq!(app.switcher_cards(), [one(&folders.c), one(&folders.a)]);
}

#[test]
fn closing_every_card_closes_the_overview() {
    let a = photo_folder(PHOTOS);
    let b = photo_folder(PHOTOS);
    let mut app = open(&a);
    app.open_in_turn(&[&b]);
    app.hold_control();
    app.control_tab();

    app.close_the_highlighted_view();
    assert!(app.switcher_is_open());
    app.close_the_highlighted_view();

    assert!(!app.switcher_is_open());
    assert!(!app.lists(&a) && !app.lists(&b));
    assert!(app.state().library_is_empty());
}
