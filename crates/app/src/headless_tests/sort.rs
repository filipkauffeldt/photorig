use photorig_core::{ColorLabel, Rating};
use rune::Key;

use super::*;
use crate::settings::SortOrder;

const MENU_ITEMS: [(&str, SortOrder); 5] = [
    ("sort-capture-time", SortOrder::CaptureTime),
    ("sort-filename", SortOrder::Filename),
    ("sort-rating", SortOrder::Rating),
    ("sort-label", SortOrder::Label),
    ("sort-tagged", SortOrder::Tagged),
];

fn five_photos_taken_in_reverse_name_order() -> TempDir {
    photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:01 10:00:05"),
        ("b.jpg", "NIKON D5", "2026:12:01 10:00:04"),
        ("c.jpg", "NIKON D5", "2026:12:01 10:00:03"),
        ("d.jpg", "NIKON D5", "2026:12:01 10:00:02"),
        ("e.jpg", "NIKON D5", "2026:12:01 10:00:01"),
    ])
}

fn index_of(app: &Harness, name: &str) -> usize {
    app.state()
        .photos
        .records()
        .iter()
        .position(|record| record.path.file_name().is_some_and(|file| file == name))
        .unwrap_or_else(|| panic!("no photo {name}"))
}

fn cursor_name(app: &Harness) -> String {
    app.state().photos.image_name(app.state().browsing.cursor())
}

fn go_to(app: &mut Harness, name: &str) {
    let cell = format!("c{}", index_of(app, name));
    app.click(&cell);
}

fn rate(app: &mut Harness, name: &str, rating: u8) {
    go_to(app, name);
    app.type_text(&rating.to_string());
}

fn turn_on_auto_advance(app: &mut Harness) {
    app.runtime
        .update(|state, _| state.settings.general.auto_advance = true);
}

fn items_with_a_check(app: &Harness) -> Vec<&'static str> {
    MENU_ITEMS
        .into_iter()
        .map(|(key, _)| key)
        .chain(["sort-reverse-order"])
        .filter(|key| {
            let item_path = app
                .runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(*key))
                .map(|element| element.path)
                .unwrap_or_else(|| panic!("no menu item {key}"));
            let check_mark = format!("{item_path}/indicator/");
            app.runtime.elements().into_iter().any(|element| {
                element.path.starts_with(&check_mark)
                    && element.role == "icon"
                    && element.opacity > 0.5
            })
        })
        .collect()
}

#[test]
fn the_sort_pill_opens_a_menu_listing_every_order_with_the_current_one_checked() {
    let mut app = synthetic(12);
    assert!(!app.shows("sort-menu-menu"));

    app.click("sort");

    for (key, _) in MENU_ITEMS {
        assert!(app.shows(key), "{key}");
    }
    assert_eq!(items_with_a_check(&app), ["sort-capture-time"]);
}

#[test]
fn the_sort_menu_lists_capture_time_and_filename_before_a_separator_and_the_marks_after_it() {
    let mut app = synthetic(12);

    app.click("sort");

    let top = |key: &str| rect_of(&app, key)[1];
    assert!(top("sort-capture-time") < top("sort-filename"));
    assert!(top("sort-filename") < top("sort-menu-sep"));
    assert!(top("sort-menu-sep") < top("sort-rating"));
    assert!(top("sort-rating") < top("sort-label"));
    assert!(top("sort-label") < top("sort-tagged"));
    assert!(top("sort-tagged") < top("sort-menu-reverse-sep"));
    assert!(top("sort-menu-reverse-sep") < top("sort-reverse-order"));
}

#[test]
fn picking_an_order_in_the_menu_sorts_closes_the_menu_and_remembers_it() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    assert_eq!(
        app.visible_names(),
        ["e.jpg", "d.jpg", "c.jpg", "b.jpg", "a.jpg"]
    );

    app.choose_sort("sort-filename");

    assert_eq!(
        app.visible_names(),
        ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]
    );
    assert!(!app.shows("sort-filename"));
    assert!(app.saved_settings().contains("sort = \"filename\""));
    app.click("sort");
    assert_eq!(items_with_a_check(&app), ["sort-filename"]);
}

#[test]
fn picking_reverse_order_reverses_the_grid_keeps_the_active_photo_and_saves_the_flag() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    go_to(&mut app, "a.jpg");
    assert_eq!(cursor_name(&app), "a.jpg");

    app.choose_sort("sort-reverse-order");

    assert_eq!(
        app.visible_names(),
        ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]
    );
    assert_eq!(cursor_name(&app), "a.jpg");
    assert_eq!(app.selected(), [index_of(&app, "a.jpg")]);
    assert!(app.state().settings.general.reverse_sort);
    assert!(app.saved_settings().contains("reverse_sort = true"));
    assert!(!app.shows("sort-reverse-order"));
    let sort = app
        .runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("sort"))
        .and_then(|element| element.label);
    assert_eq!(sort.as_deref(), Some("Capture time, reversed"));
    app.click("sort");
    assert_eq!(
        items_with_a_check(&app),
        ["sort-capture-time", "sort-reverse-order"]
    );
    app.click("sort-filename");
    assert!(!app.shows("sort-filename"));
    assert!(app.state().settings.general.reverse_sort);
    assert_eq!(
        app.visible_names(),
        ["e.jpg", "d.jpg", "c.jpg", "b.jpg", "a.jpg"]
    );
}

#[test]
fn every_order_in_the_menu_is_one_the_pill_names() {
    let mut app = synthetic(12);

    for (key, sort) in MENU_ITEMS {
        app.choose_sort(key);

        assert_eq!(app.state().settings.general.sort, sort);
        assert!(app.shows_text(sort.name()), "{}", sort.name());
    }
}

#[test]
fn escape_closes_the_sort_menu_and_keeps_the_order() {
    let mut app = synthetic(12);
    app.click("sort");

    app.press(Key::Escape);

    assert!(!app.shows("sort-rating"));
    assert_eq!(app.state().settings.general.sort, SortOrder::CaptureTime);
}

#[test]
fn rating_sorts_highest_first_and_ties_by_capture_time() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    rate(&mut app, "b.jpg", 2);
    rate(&mut app, "d.jpg", 5);
    rate(&mut app, "a.jpg", 2);

    app.choose_sort("sort-rating");

    assert_eq!(
        app.visible_names(),
        ["d.jpg", "b.jpg", "a.jpg", "e.jpg", "c.jpg"]
    );
}

#[test]
fn label_sorts_in_label_order_then_unlabeled_and_ties_by_capture_time() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    for (name, label_key) in [("a.jpg", '1'), ("b.jpg", '4'), ("d.jpg", '1')] {
        go_to(&mut app, name);
        app.command_key(label_key);
    }

    app.choose_sort("sort-label");

    let labels: Vec<_> = app
        .state()
        .browsing
        .order()
        .visible()
        .iter()
        .map(|&index| app.state().photos.records()[index].label)
        .collect();
    assert_eq!(
        labels,
        [
            Some(ColorLabel::Red),
            Some(ColorLabel::Red),
            Some(ColorLabel::Blue),
            None,
            None
        ]
    );
    assert_eq!(
        app.visible_names(),
        ["d.jpg", "a.jpg", "b.jpg", "e.jpg", "c.jpg"]
    );
}

#[test]
fn tagged_photos_come_first_and_ties_follow_capture_time() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    for name in ["b.jpg", "e.jpg"] {
        go_to(&mut app, name);
        app.type_text("t");
    }

    app.choose_sort("sort-tagged");

    assert_eq!(
        app.visible_names(),
        ["e.jpg", "b.jpg", "d.jpg", "c.jpg", "a.jpg"]
    );
}

#[test]
fn rating_a_photo_re_sorts_but_the_cursor_stays_on_that_photo() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    app.choose_sort("sort-rating");
    go_to(&mut app, "a.jpg");
    assert_eq!(
        app.visible_names().last().map(String::as_str),
        Some("a.jpg")
    );

    app.type_text("4");

    assert_eq!(
        app.visible_names().first().map(String::as_str),
        Some("a.jpg")
    );
    assert_eq!(cursor_name(&app), "a.jpg");
    assert_eq!(app.selected(), [index_of(&app, "a.jpg")]);
}

#[test]
fn tagging_in_the_grid_keeps_the_re_sorted_photo_in_view() {
    let mut app = synthetic(2_000);
    app.choose_sort("sort-tagged");
    app.press(Key::End);
    let last = app.state().browsing.cursor();
    assert!(app.shows(&format!("c{last}")));

    app.type_text("t");

    assert_eq!(app.state().browsing.order().position_of(last), Some(0));
    assert_eq!(app.state().browsing.cursor(), last);
    assert!(app.shows(&format!("c{last}")));
}

#[test]
fn a_mark_that_does_not_affect_the_order_leaves_it_alone() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    app.choose_sort("sort-rating");
    let before = app.visible_names();

    go_to(&mut app, "c.jpg");
    app.type_text("t");

    assert_eq!(app.visible_names(), before);
}

#[test]
fn auto_advance_walks_the_photos_as_ordered_when_the_key_was_pressed_while_sorted_by_rating() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    app.choose_sort("sort-rating");
    turn_on_auto_advance(&mut app);
    go_to(&mut app, "e.jpg");
    assert_eq!(
        app.visible_names(),
        ["e.jpg", "d.jpg", "c.jpg", "b.jpg", "a.jpg"]
    );

    let mut visited = vec![cursor_name(&app)];
    for rating in [1, 5, 3, 2] {
        app.type_text(&rating.to_string());
        visited.push(cursor_name(&app));
    }

    assert_eq!(visited, ["e.jpg", "d.jpg", "c.jpg", "b.jpg", "a.jpg"]);
    let ratings: Vec<_> = ["e.jpg", "d.jpg", "c.jpg", "b.jpg"]
        .map(|name| app.state().photos.records()[index_of(&app, name)].rating)
        .into();
    assert_eq!(
        ratings,
        [
            Rating::new(1).unwrap(),
            Rating::new(5).unwrap(),
            Rating::new(3).unwrap(),
            Rating::new(2).unwrap()
        ]
    );
    assert_eq!(
        app.visible_names(),
        ["d.jpg", "c.jpg", "b.jpg", "e.jpg", "a.jpg"]
    );
}

#[test]
fn auto_advance_goes_to_the_old_neighbour_even_when_the_rated_photo_moves_away() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    app.choose_sort("sort-rating");
    turn_on_auto_advance(&mut app);
    go_to(&mut app, "c.jpg");

    app.type_text("5");

    assert_eq!(cursor_name(&app), "b.jpg");
    assert_eq!(
        app.visible_names().first().map(String::as_str),
        Some("c.jpg")
    );
    assert_eq!(app.selected(), [index_of(&app, "b.jpg")]);
}

#[test]
fn auto_advance_does_not_repeat_or_skip_when_ratings_are_lowered_down_the_list() {
    let folder = five_photos_taken_in_reverse_name_order();
    let mut app = open(&folder);
    for name in ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"] {
        rate(&mut app, name, 5);
    }
    app.choose_sort("sort-rating");
    turn_on_auto_advance(&mut app);
    go_to(&mut app, "e.jpg");
    let ordered_at_the_start = app.visible_names();

    let mut visited = vec![cursor_name(&app)];
    for _ in 0..4 {
        app.type_text("1");
        visited.push(cursor_name(&app));
    }

    assert_eq!(visited, ordered_at_the_start);
}

#[test]
fn marks_found_on_disk_while_sorted_by_rating_move_the_photos() {
    let folder = five_photos_taken_in_reverse_name_order();
    let rated_on_disk = photorig_meta::PhotoMetadata {
        rating: Rating::new(4).unwrap(),
        ..photorig_meta::PhotoMetadata::default()
    };
    photorig_meta::write_photo_metadata(&folder.path().join("a.jpg"), &rated_on_disk).unwrap();
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("settings.toml"),
        "[general]\nsort = \"rating\"\n",
    )
    .unwrap();
    let mut app = launch_with_config(
        Options {
            folder: Some(folder.path().to_owned()),
            ..Options::default()
        },
        config,
    );

    app.wait_until("the rating on disk", |state| {
        let first = state.browsing.order().first();
        first.is_some_and(|index| state.photos.image_name(index) == "a.jpg")
    });

    assert_eq!(
        app.visible_names().first().map(String::as_str),
        Some("a.jpg")
    );
}

#[test]
fn the_sort_menu_opens_from_the_folded_header_icon_too() {
    let options = Options {
        synthetic_count: 12,
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), (1100.0, 800.0));
    assert!(!app.shows_text("Capture time"));

    app.choose_sort("sort-tagged");

    assert_eq!(app.state().settings.general.sort, SortOrder::Tagged);
}

#[test]
fn the_pill_is_wide_enough_for_the_longest_order_name() {
    let mut app = synthetic(12);
    let pill = rect_of(&app, "sort");

    for reversed in [false, true] {
        for (key, sort) in MENU_ITEMS {
            app.choose_sort(key);
            if app.state().settings.general.reverse_sort != reversed {
                app.choose_sort("sort-reverse-order");
            }
            let name = app
                .runtime
                .elements()
                .into_iter()
                .find(|element| element.text.as_deref() == Some(sort.name()))
                .unwrap_or_else(|| panic!("no pill text {}", sort.name()));

            assert_eq!(rect_of(&app, "sort"), pill);
            assert!(name.rect[0] >= pill[0] && name.rect[0] + name.rect[2] <= pill[0] + pill[2]);
            assert!(!name.text_cut, "{}", sort.name());
            if reversed {
                let arrow = app
                    .runtime
                    .elements()
                    .into_iter()
                    .find(|element| element.key.as_deref() == Some("sort-reversed"))
                    .unwrap_or_else(|| panic!("no arrow beside {}", sort.name()));
                assert!(
                    arrow.rect[0] >= pill[0] && arrow.rect[0] + arrow.rect[2] <= pill[0] + pill[2]
                );
                assert!(name.rect[0] + name.rect[2] <= arrow.rect[0]);
            }
        }
    }
}

#[test]
fn settings_offer_all_five_orders_in_general() {
    let mut app = synthetic(12);
    app.command_key(',');

    for sort in SortOrder::ALL {
        app.click_view(sort.name());

        assert_eq!(app.state().settings.general.sort, sort);
    }
}

#[test]
fn the_sort_chosen_in_settings_is_the_one_the_menu_checks() {
    let mut app = synthetic(12);
    app.command_key(',');
    app.click_view("Label");
    app.click("close-settings");

    app.click("sort");

    assert_eq!(items_with_a_check(&app), ["sort-label"]);
}

#[test]
fn the_settings_sort_choice_shows_every_name_whole() {
    let mut app = synthetic(12);
    app.command_key(',');

    for sort in SortOrder::ALL {
        let label = app
            .runtime
            .elements()
            .into_iter()
            .find(|element| {
                element.role == "radio" && element.label.as_deref() == Some(sort.name())
            })
            .unwrap_or_else(|| panic!("no choice {}", sort.name()));
        let dialog = rect_of(&app, "settings");

        assert!(
            label.rect[0] + label.rect[2] <= dialog[0] + dialog[2],
            "{}",
            sort.name()
        );
        let text_cut = app
            .runtime
            .elements()
            .into_iter()
            .any(|element| element.text.as_deref() == Some(sort.name()) && element.text_cut);
        assert!(!text_cut, "{}", sort.name());
    }
}
