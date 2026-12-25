use photorig_core::{MetadataFields, Rating};
use photorig_meta::{PhotoMetadata, write_photo_metadata};
use rune::Key;

use super::undo_marks::{caption_of, five_photos, marks_shown, redo, undo};
use super::*;
use crate::state::{Choice, MarkOption};

fn captioned_on_disk(folder: &TempDir, name: &str, caption: &str) {
    let metadata = PhotoMetadata {
        fields: MetadataFields {
            description: Some(caption.to_owned()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&folder.path().join(name), &metadata).unwrap();
}

fn type_caption(app: &mut Harness, text: &str) {
    app.command_key('i');
    app.type_text(text);
    app.press(Key::Escape);
}

fn cursor_and_selection(app: &Harness) -> (usize, Vec<usize>) {
    (app.state().browsing.cursor(), app.selected())
}

#[test]
fn undoing_a_caption_edited_on_another_photo_goes_back_to_that_photo() {
    let folder = five_photos();
    captioned_on_disk(&folder, "a.jpg", "Fans arrive");
    let mut app = open(&folder);
    type_caption(&mut app, " early");
    app.click("c1");

    undo(&mut app);

    assert_eq!(cursor_and_selection(&app), (0, vec![0]));
    assert_eq!(caption_of(&app, 0), "Fans arrive");
}

#[test]
fn undoing_a_caption_on_the_photo_in_view_stays_on_it() {
    let folder = five_photos();
    captioned_on_disk(&folder, "b.jpg", "Fans arrive");
    let mut app = open(&folder);
    app.click("c1");
    type_caption(&mut app, " early");

    undo(&mut app);

    assert_eq!(cursor_and_selection(&app), (1, vec![1]));
    assert_eq!(caption_of(&app, 1), "Fans arrive");
}

#[test]
fn undoing_a_batch_rating_selects_its_photos_with_the_cursor_on_the_first() {
    let folder = five_photos();
    let mut app = open(&folder);
    app.command_key('a');
    app.type_text("5");
    app.click("c3");

    undo(&mut app);

    assert_eq!(cursor_and_selection(&app), (0, vec![0, 1, 2, 3, 4]));
}

#[test]
fn undoing_a_rating_that_advanced_the_cursor_returns_to_the_rated_photo() {
    let folder = five_photos();
    let mut app = open(&folder);
    app.click("auto-advance");
    app.click("c2");

    app.type_text("3");
    assert_eq!(app.state().browsing.cursor(), 3);
    undo(&mut app);

    assert_eq!(cursor_and_selection(&app), (2, vec![2]));
    assert_eq!(marks_shown(&app, 2).0, Rating::default());
    redo(&mut app);
    assert_eq!(cursor_and_selection(&app), (2, vec![2]));
    assert_eq!(marks_shown(&app, 2).0, Rating::new(3).unwrap());
}

#[test]
fn undo_puts_a_photo_back_in_its_place_under_a_rating_sort_and_filter() {
    let folder = five_photos();
    let mut app = open(&folder);
    for (cell, stars) in [("c0", "3"), ("c1", "2"), ("c2", "1")] {
        app.click(cell);
        app.type_text(stars);
    }
    app.choose_sort("sort-rating");
    app.runtime.update(|state, transaction| {
        let five_stars = MarkOption::Rating(Rating::new(5).unwrap());
        state.change_mark_filter(|marks| marks.choose(five_stars, Choice::Hide), transaction);
    });
    app.settle();
    app.click("c1");
    let in_place = app.visible_names();

    app.type_text("5");
    assert!(!app.visible_names().contains(&"b.jpg".to_owned()));
    undo(&mut app);

    assert_eq!(app.visible_names(), in_place);
    assert_eq!(cursor_and_selection(&app), (1, vec![1]));
}
