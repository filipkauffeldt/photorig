use photorig_core::Rating;
use rune::Key;

use super::{Harness, synthetic};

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

    app.press(Key::Down);
    app.press(Key::Down);

    assert_ne!(focused_key(&app).as_deref(), Some("menu-tag"));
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
