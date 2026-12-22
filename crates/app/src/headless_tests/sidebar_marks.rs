use photorig_core::{ColorLabel, Rating};
use rune::Color;

use super::*;
use crate::settings::PanelEdge;
use crate::theme::colors;

fn record_marks(app: &Harness, index: usize) -> (Rating, Option<ColorLabel>, bool) {
    let record = &app.state().photos.records()[index];
    (record.rating, record.label, record.tagged)
}

fn star_inks(app: &Harness) -> Vec<Option<Color>> {
    (1..=5)
        .map(|stars| {
            let elements = app.runtime.elements();
            let key = format!("mark-star-{stars}");
            let button = elements
                .iter()
                .position(|element| element.key.as_deref() == Some(key.as_str()))
                .unwrap_or_else(|| panic!("no element {key:?}"));
            elements
                .iter()
                .find(|element| element.parent == Some(button))
                .and_then(|glyph| glyph.text_color)
        })
        .collect()
}

fn lit_stars(app: &Harness, ink: Color) -> usize {
    star_inks(app)
        .into_iter()
        .filter(|&star| star == Some(ink))
        .count()
}

fn select_three(app: &mut Harness) {
    app.click("c1");
    app.click_holding("c3", shift());
}

#[test]
fn clicking_a_star_rates_the_photo() {
    let mut app = synthetic(5);

    app.click("mark-star-3");

    assert_eq!(
        app.state().photos.records()[0].rating,
        Rating::new(3).unwrap()
    );
}

#[test]
fn clicking_the_lit_star_again_clears_the_rating() {
    let mut app = synthetic(5);

    app.click("mark-star-3");
    app.click("mark-star-3");

    assert_eq!(app.state().photos.records()[0].rating, Rating::default());
}

#[test]
fn hovering_a_star_lights_every_star_up_to_it() {
    let mut app = synthetic(5);

    let (x, y) = app.position("mark-star-4");
    app.runtime.pointer_move(x, y);
    app.settle();
    assert_eq!(lit_stars(&app, colors().text), 4);

    let (x, y) = app.position("mark-star-2");
    app.runtime.pointer_move(x, y);
    app.settle();
    assert_eq!(lit_stars(&app, colors().text), 2);

    let (x, y) = app.position("c3");
    app.runtime.pointer_move(x, y);
    app.settle();
    assert_eq!(lit_stars(&app, colors().text), 0);
}

#[test]
fn clicking_a_dot_sets_the_label_and_clicking_it_again_clears_it() {
    let mut app = synthetic(5);

    app.click("mark-label-Green");
    assert_eq!(
        app.state().photos.records()[0].label,
        Some(ColorLabel::Green)
    );
    app.click("mark-label-Blue");
    assert_eq!(
        app.state().photos.records()[0].label,
        Some(ColorLabel::Blue)
    );
    app.click("mark-label-Blue");

    assert_eq!(app.state().photos.records()[0].label, None);
}

#[test]
fn clicking_the_square_toggles_tagging() {
    let mut app = synthetic(5);

    app.click("mark-tag");
    assert!(app.state().photos.records()[0].tagged);
    app.click("mark-tag");

    assert!(!app.state().photos.records()[0].tagged);
}

#[test]
fn a_click_marks_every_selected_photo() {
    let mut app = synthetic(5);
    select_three(&mut app);

    app.click("mark-star-4");
    app.click("mark-label-Yellow");
    app.click("mark-tag");

    for index in 1..=3 {
        assert_eq!(
            record_marks(&app, index),
            (Rating::new(4).unwrap(), Some(ColorLabel::Yellow), true)
        );
    }
    assert_eq!(record_marks(&app, 4), (Rating::default(), None, false));
}

#[test]
fn differing_marks_show_as_unset_with_a_mixed_note() {
    let mut app = synthetic(5);
    app.click("c1");
    app.click("mark-star-2");
    select_three(&mut app);

    assert!(app.shows_text("mixed"));
    assert_eq!(lit_stars(&app, colors().line_strong), 5);
}

#[test]
fn a_click_on_mixed_marks_sets_what_some_photos_already_share() {
    let mut app = synthetic(5);
    select_three(&mut app);
    app.click("mark-label-Red");
    app.click("mark-tag");
    app.click("c1");
    app.click("mark-star-2");
    select_three(&mut app);

    app.click("mark-label-Red");
    app.click("c1");
    app.click("mark-star-3");
    select_three(&mut app);
    app.click("mark-tag");

    for index in 1..=3 {
        let record = &app.state().photos.records()[index];
        assert_eq!((record.label, record.tagged), (Some(ColorLabel::Red), true));
    }
}

#[test]
fn clicks_do_not_auto_advance() {
    let mut app = synthetic(5);
    app.runtime
        .update(|state, _| state.settings.general.auto_advance = true);
    app.settle();

    app.click("mark-star-3");
    app.click("mark-label-Red");
    app.click("mark-tag");

    assert_eq!(app.state().browsing.cursor(), 0);
    assert_eq!(
        record_marks(&app, 0),
        (Rating::new(3).unwrap(), Some(ColorLabel::Red), true)
    );
}

#[test]
fn nothing_moves_between_an_unmarked_and_a_fully_marked_photo() {
    let mut app = synthetic(5);
    let watched = [
        "marks-row",
        "mark-star-1",
        "mark-star-5",
        "mark-label-Red",
        "mark-label-Purple",
        "mark-tag",
        "inspector-scroll",
        "info",
    ];
    let rects = |app: &Harness| watched.map(|key| rect_of(app, key));
    let unmarked = rects(&app);

    app.click("mark-star-5");
    app.click("mark-label-Red");
    app.click("mark-tag");

    assert_eq!(rects(&app), unmarked);
}

#[test]
fn a_mixed_selection_keeps_every_mark_where_it_was_and_inside_the_sidebar() {
    let mut app = synthetic(5);
    let watched = ["mark-star-1", "mark-label-Red", "mark-tag"];
    let lefts = |app: &Harness| watched.map(|key| rect_of(app, key)[0]);
    let single = lefts(&app);
    app.click("c1");
    app.click("mark-star-2");

    select_three(&mut app);

    assert_eq!(lefts(&app), single);
    let [row_left, _, row_width, _] = rect_of(&app, "marks-row");
    let [mixed_left, _, mixed_width, _] = rect_of(&app, "marks-mixed");
    assert!(mixed_left + mixed_width <= row_left + row_width);
}

#[test]
fn every_mark_is_a_labelled_button() {
    let app = synthetic(5);

    for (key, label) in [
        ("mark-star-3", "3 stars"),
        ("mark-label-Red", "Red label"),
        ("mark-tag", "Tag"),
    ] {
        let element = app
            .runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"));
        assert_eq!(
            (element.role, element.label.as_deref()),
            ("button", Some(label))
        );
    }
}

#[test]
fn the_narrowest_sidebar_still_holds_every_mark() {
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.settings.panels.set_length(PanelEdge::Metadata, 0.0);
    });
    app.settle();
    select_three(&mut app);
    app.click("mark-star-2");
    app.click("c1");
    app.click("mark-star-4");

    select_three(&mut app);

    let [row_left, _, row_width, _] = rect_of(&app, "marks-row");
    for key in [
        "mark-star-1",
        "mark-label-Purple",
        "mark-tag",
        "marks-mixed",
    ] {
        let [left, _, width, _] = rect_of(&app, key);
        assert!(
            left >= row_left && left + width <= row_left + row_width + 0.5,
            "{key}"
        );
    }
}
