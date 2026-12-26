use photorig_core::Rating;
use rune::Key;

use super::{Harness, synthetic};

const CELLS_IN_ARROW_ORDER: [&str; 19] = [
    "menu-tag",
    "menu-rating-rejected",
    "menu-rating-1",
    "menu-rating-2",
    "menu-rating-3",
    "menu-rating-4",
    "menu-rating-5",
    "menu-label-Red",
    "menu-label-Yellow",
    "menu-label-Green",
    "menu-label-Blue",
    "menu-label-Purple",
    "menu-label-clear",
    "menu-copy-metadata",
    "menu-same-as-previous",
    "menu-apply-template",
    "menu-rotate-left",
    "menu-rotate-right",
    "menu-crop",
];

fn open_menu_on(app: &mut Harness, index: usize) {
    app.runtime.update(move |state, transaction| {
        let press = rune::PointerPress { x: 420.0, y: 150.0 };
        state.open_photo_menu(index, press, transaction);
    });
    app.settle();
}

fn focused_key(app: &Harness) -> Option<String> {
    (app.runtime.elements().into_iter())
        .find(|element| element.focused)
        .and_then(|element| element.key)
}

#[test]
fn clicking_the_current_star_in_the_menu_clears_the_rating() {
    let mut app = synthetic(10);

    open_menu_on(&mut app, 2);
    app.click("menu-rating-3");
    assert_eq!(
        app.state().photos.records()[2].rating,
        Rating::new(3).unwrap()
    );
    open_menu_on(&mut app, 2);
    app.click("menu-rating-3");

    assert_eq!(app.state().photos.records()[2].rating, Rating::default());
    assert_eq!(app.state().menus.photo_menu(), None);
}

#[test]
fn the_arrow_keys_walk_the_menu_instead_of_the_grid_behind_it() {
    let mut app = synthetic(10);
    open_menu_on(&mut app, 2);

    let mut walked = vec![focused_key(&app).unwrap()];
    for _ in 1..CELLS_IN_ARROW_ORDER.len() {
        app.press(Key::Down);
        walked.push(focused_key(&app).unwrap());
    }

    assert_eq!(walked, CELLS_IN_ARROW_ORDER);
    assert_eq!(app.state().browsing.focused_index(), Some(2));
}

#[test]
fn enter_picks_the_focused_cell_and_closes_the_menu() {
    let mut app = synthetic(10);
    open_menu_on(&mut app, 2);

    app.press(Key::Down);
    app.press(Key::Enter);

    assert_eq!(app.state().photos.records()[2].rating, Rating::REJECTED);
    assert_eq!(app.state().menus.photo_menu(), None);
}

#[test]
fn a_greyed_out_cell_leaves_the_menu_open() {
    let mut app = synthetic(10);
    open_menu_on(&mut app, 2);

    app.click("menu-paste-crop");

    assert!(app.is_disabled("menu-paste-crop"));
    assert!(app.state().menus.photo_menu().is_some());
}
