use photorig_core::Rating;
use rune::Key;

use super::*;

fn marked_app() -> Harness {
    let mut app = synthetic(40);
    app.click("c1");
    app.type_text("t");
    app.type_text("5");
    app.click("c2");
    app.type_text("t");
    app.click("c4");
    app.type_text("3");
    app
}

fn show_tagged_only(app: &mut Harness) {
    app.key_with(Key::Command('t'), shift_command());
}

fn show_rated_only(app: &mut Harness) {
    app.key_with(Key::Command('r'), shift_command());
}

fn filters_off(app: &mut Harness) {
    app.key_with(Key::Backspace, shift_command());
}

fn shown_and_cursor(app: &Harness) -> (Vec<usize>, usize) {
    (
        app.state().browsing.order().visible().to_vec(),
        app.state().browsing.cursor(),
    )
}

#[test]
fn show_tagged_only_matches_unchecking_untagged_and_toggles_back() {
    let mut by_key = marked_app();
    let mut by_pill = marked_app();

    show_tagged_only(&mut by_key);
    by_pill.click("filter-untagged");
    assert_eq!(
        by_key.state().browsing.filter(),
        by_pill.state().browsing.filter()
    );
    assert_eq!(by_key.state().browsing.order().visible(), [1, 2]);
    show_tagged_only(&mut by_key);
    by_pill.click("filter-untagged");

    assert_eq!(
        by_key.state().browsing.filter(),
        by_pill.state().browsing.filter()
    );
    assert_eq!(by_key.state().browsing.order().len(), 40);
}

#[test]
fn show_rated_only_matches_unchecking_rejected_and_zero_stars_and_toggles_back() {
    let mut by_key = marked_app();
    let mut by_pill = marked_app();

    show_rated_only(&mut by_key);
    by_pill.click("filter-rejected");
    by_pill.click("filter-star-0");
    assert_eq!(
        by_key.state().browsing.filter(),
        by_pill.state().browsing.filter()
    );
    assert_eq!(by_key.state().browsing.order().visible(), [1, 4]);
    show_rated_only(&mut by_key);
    by_pill.click("filter-rejected");
    by_pill.click("filter-star-0");

    assert_eq!(
        by_key.state().browsing.filter(),
        by_pill.state().browsing.filter()
    );
    assert_eq!(by_key.state().browsing.order().len(), 40);
}

#[test]
fn show_tagged_only_switches_the_tag_group_back_on() {
    let mut app = marked_app();
    app.click("filter-tags");

    show_tagged_only(&mut app);

    assert!(app.state().browsing.filter().marks.tags.enabled);
    assert_eq!(app.state().browsing.order().visible(), [1, 2]);
}

#[test]
fn filters_off_matches_switching_every_group_off_and_keeps_the_boxes() {
    let mut by_key = marked_app();
    let mut by_pill = marked_app();
    for app in [&mut by_key, &mut by_pill] {
        app.click("filter-untagged");
        app.click("filter-star-0");
    }

    filters_off(&mut by_key);
    by_pill.click("filter-tags");
    by_pill.click("filter-stars");
    by_pill.click("filter-labels");

    assert_eq!(
        by_key.state().browsing.filter(),
        by_pill.state().browsing.filter()
    );
    assert_eq!(by_key.state().browsing.order().len(), 40);
    let marks = &by_key.state().browsing.filter().marks;
    assert!(!marks.tags.enabled && !marks.stars.enabled && !marks.labels.enabled);
    assert!(!marks.tags.is_checked(1) && !marks.is_rating_checked(Rating::default()));
}

#[test]
fn the_cursor_stays_on_a_photo_that_remains_shown() {
    let mut app = marked_app();
    app.click("c2");

    show_tagged_only(&mut app);

    assert_eq!(shown_and_cursor(&app), (vec![1, 2], 2));
    assert_eq!(app.selected(), [2]);
}

#[test]
fn a_hidden_cursor_photo_hands_over_as_the_pills_do() {
    let mut by_key = marked_app();
    let mut by_pill = marked_app();
    by_key.click("c2");
    by_pill.click("c2");

    show_rated_only(&mut by_key);
    by_pill.click("filter-rejected");
    by_pill.click("filter-star-0");

    assert_eq!(shown_and_cursor(&by_key), shown_and_cursor(&by_pill));
    assert_eq!(by_key.selected(), by_pill.selected());
    assert_ne!(by_key.state().browsing.cursor(), 2);
}
