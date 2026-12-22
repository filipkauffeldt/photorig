use photorig_core::Rating;
use photorig_meta::read_photo_metadata;
use rune::{Key, Mods};

use super::undo_marks::{caption_of, five_photos, marks_shown, undo};
use super::*;

fn ratings_shown(app: &Harness) -> Vec<Rating> {
    (0..5).map(|index| marks_shown(app, index).0).collect()
}

fn rating_saved(app: &mut Harness, folder: &TempDir, name: &str) -> Rating {
    app.runtime.state.metadata.wait_for_saves();
    read_photo_metadata(&folder.path().join(name))
        .unwrap()
        .rating
}

fn stars(count: u8) -> Rating {
    Rating::new(count).unwrap()
}

#[test]
fn x_rejects_the_selected_photos_and_clears_them_only_when_all_are_rejected() {
    let folder = five_photos();
    let mut app = open(&folder);
    app.type_text("x");
    app.command_key('a');

    app.type_text("x");
    assert_eq!(ratings_shown(&app), [Rating::REJECTED; 5]);
    assert_eq!(rating_saved(&mut app, &folder, "e.jpg"), Rating::REJECTED);

    app.type_text("x");
    assert_eq!(ratings_shown(&app), [Rating::default(); 5]);
    assert_eq!(rating_saved(&mut app, &folder, "e.jpg"), Rating::default());
}

#[test]
fn undoing_a_rejection_gives_back_the_stars_or_the_rejection_each_photo_had() {
    let folder = five_photos();
    let mut app = open(&folder);
    app.type_text("3");
    app.click("c1");
    app.type_text("x");
    app.command_key('a');
    app.type_text("x");

    undo(&mut app);

    assert_eq!(ratings_shown(&app)[..2], [stars(3), Rating::REJECTED]);
    assert_eq!(rating_saved(&mut app, &folder, "a.jpg"), stars(3));
    assert_eq!(rating_saved(&mut app, &folder, "b.jpg"), Rating::REJECTED);
}

#[test]
fn rejecting_one_photo_moves_on_when_auto_advance_is_on() {
    let mut app = synthetic(10);
    app.click("auto-advance");

    app.type_text("x");

    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn alt_x_rejects_from_a_caption_where_plain_x_is_typed() {
    let folder = five_photos();
    let mut app = open(&folder);
    app.command_key('i');
    app.type_text("x");

    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    app.key_with(Key::Text("x".into()), alt);
    app.press(Key::Escape);

    assert_eq!(ratings_shown(&app)[0], Rating::REJECTED);
    assert_eq!(caption_of(&app, 0), "x");
}

#[test]
fn the_rejected_mark_takes_the_place_of_the_stars_and_clicking_it_clears_it() {
    let mut app = synthetic(10);
    app.type_text("x");
    assert!(app.shows("mark-rejected") && !app.shows("mark-star-1"));
    assert!(app.shows("cell-rating0"));
    app.type_text("e");
    assert!(app.shows("strip-stars0"));

    app.click("mark-rejected");

    assert!(app.shows("mark-star-1") && !app.shows("strip-stars0"));
    assert_eq!(app.state().photos.records()[0].rating, Rating::default());
}

#[test]
fn a_rejected_photo_is_named_as_rejected() {
    let mut app = synthetic(10);
    let name = app.state().photos.image_name(0);

    app.type_text("x");

    let tile = app
        .runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("c0"))
        .and_then(|element| element.accessible_name);
    assert_eq!(tile, Some(format!("{name}, rejected")));
}

#[test]
fn the_context_menu_rejects_beside_the_stars() {
    let mut app = synthetic(10);
    app.runtime.update(|state, transaction| {
        let press = rune::PointerPress { x: 420.0, y: 150.0 };
        state.open_photo_menu(2, press, transaction);
    });
    app.settle();

    app.click("menu-rating-rejected");

    assert_eq!(app.state().photos.records()[2].rating, Rating::REJECTED);
}
