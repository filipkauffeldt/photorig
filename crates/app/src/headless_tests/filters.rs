use rune::Key;

use super::*;
use crate::state::ViewMode;

fn marked_app() -> Harness {
    let mut app = synthetic(40);
    app.click("c1");
    app.type_text("t");
    app.type_text("5");
    app.click("c2");
    app.type_text("t");
    app.command_key('1');
    app.click("c4");
    app.type_text("3");
    app.command_key('3');
    app
}

#[test]
fn groups_combine_and_clear_shows_everything_again() {
    let mut app = marked_app();

    app.click("filter-tagged");
    assert_eq!(app.state().browsing.order().visible(), [1, 2]);
    app.click("filter-star-1");
    assert_eq!(app.state().browsing.order().visible(), [1]);
    app.click("filter-tagged");
    assert_eq!(app.state().browsing.order().visible(), [1, 4]);
    app.click("filter-clear");

    assert_eq!(app.state().browsing.order().len(), 40);
}

#[test]
fn clear_is_there_only_while_something_is_filtered_out() {
    let mut app = marked_app();
    assert!(!app.shows("filter-clear"));

    app.click("filter-star-1");
    assert!(app.shows("filter-clear"));
    app.click("filter-star-1");

    assert!(!app.shows("filter-clear"));
}

#[test]
fn filtering_leaves_the_header_controls_where_they_are() {
    let mut app = marked_app();
    let unfiltered = ["filter-tagged", "sort"].map(|key| element_rect(&app, key));

    app.click("filter-star-1");

    assert!(app.shows("filter-clear"));
    let filtered = ["filter-tagged", "sort"].map(|key| element_rect(&app, key));
    assert_eq!(filtered, unfiltered);
}

fn element_rect(app: &Harness, key: &str) -> [f32; 4] {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"))
        .rect
}

#[test]
fn a_click_shows_only_that_colour_and_a_command_click_adds_another() {
    let mut app = marked_app();

    app.click("filter-red");
    assert_eq!(app.state().browsing.order().visible(), [2]);
    app.click("filter-green");
    assert_eq!(app.state().browsing.order().visible(), [4]);
    app.click_holding("filter-red", command());
    assert_eq!(app.state().browsing.order().visible(), [2, 4]);
    app.click_holding("filter-green", command());

    assert_eq!(app.state().browsing.order().visible(), [2]);
}

#[test]
fn a_right_click_hides_a_colour_and_a_click_shows_it_again() {
    let mut app = marked_app();

    app.right_click("filter-red");
    assert_eq!(app.state().browsing.order().len(), 39);
    assert!(!app.state().browsing.order().contains(2));
    app.right_click("filter-no-label");
    assert_eq!(app.state().browsing.order().visible(), [4]);
    app.click("filter-red");

    assert_eq!(app.state().browsing.order().visible(), [2, 4]);
}

#[test]
fn a_star_shows_that_rating_and_up_and_the_popover_picks_an_exact_one() {
    let mut app = marked_app();

    app.click("filter-star-3");
    assert_eq!(app.state().browsing.order().visible(), [1, 4]);
    app.click("detail-filter-button");
    app.click("filter-rating-3");

    assert_eq!(app.state().browsing.order().visible(), [4]);
}

#[test]
fn a_right_click_on_a_star_shows_only_photos_with_fewer() {
    let mut app = marked_app();

    app.right_click("filter-star-5");
    assert_eq!(app.state().browsing.order().len(), 39);
    assert!(!app.state().browsing.order().contains(1));
    app.right_click("filter-star-1");
    assert_eq!(app.state().browsing.order().len(), 38);
    app.right_click("filter-star-1");

    assert_eq!(app.state().browsing.order().len(), 40);
}

#[test]
fn the_rejected_flag_shows_or_hides_rejected_photos() {
    let mut app = marked_app();
    app.click("c0");
    app.type_text("x");

    app.click("filter-rejected");
    assert_eq!(app.state().browsing.order().visible(), [0]);
    app.right_click("filter-rejected");

    assert_eq!(app.state().browsing.order().len(), 39);
    assert!(!app.state().browsing.order().contains(0));
}

#[test]
fn navigation_and_the_filmstrip_stay_inside_the_filter() {
    let mut app = marked_app();
    app.click("filter-tagged");
    app.press(Key::Home);

    app.press(Key::Right);
    assert_eq!(app.state().browsing.cursor(), 2);
    app.press(Key::Right);
    assert_eq!(app.state().browsing.cursor(), 2);
    app.press(Key::Enter);

    assert!(app.shows("s1") && app.shows("s2") && !app.shows("s3"));
}

#[test]
fn a_photo_that_leaves_the_filter_hands_the_cursor_to_the_next_one() {
    let mut app = marked_app();
    app.click("filter-tagged");
    app.click("c1");

    app.type_text("t");

    assert_eq!(app.state().browsing.order().visible(), [2]);
    assert_eq!(
        (app.state().browsing.cursor(), app.selected()),
        (2, vec![2])
    );
    app.type_text("t");
    assert!(app.state().browsing.order().is_empty() && !app.shows("inspector"));
}

#[test]
fn the_focused_photo_is_selected_again_after_a_filter_that_matched_nothing() {
    let mut app = synthetic(40);
    app.click("c3");

    app.click("filter-tagged");
    assert!(app.state().browsing.order().is_empty());
    app.click("filter-clear");

    assert_eq!(
        (app.state().browsing.cursor(), app.selected()),
        (3, vec![3])
    );
}

#[test]
fn counts_follow_the_marks_and_the_filter() {
    let mut app = marked_app();

    app.click("filter-tagged");

    assert!(app.shows_text("2 / 40 photos · 2 tagged · 1 selected"));
}

#[test]
fn search_narrows_by_file_name_and_escape_clears_it() {
    let mut app = synthetic(40);

    app.command_key('f');
    app.type_text("8339");

    assert_eq!(app.visible_names(), ["_DSC8339.NEF"]);
    assert_eq!(app.state().photos.records()[0].rating.stars(), 0);
    app.press(Key::Escape);
    assert_eq!(app.state().browsing.order().len(), 40);
    assert!(!app.shows("search"));
}

#[test]
fn search_also_finds_the_caption_and_keywords_saved_beside_the_photos() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON D5", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON D5", "2026:12:01 10:00:02"),
    ]);
    let described = |caption: &str, keywords: &[&str]| photorig_meta::PhotoMetadata {
        fields: photorig_core::MetadataFields {
            description: Some(caption.into()),
            keywords: keywords.iter().map(|word| (*word).to_owned()).collect(),
            ..photorig_core::MetadataFields::default()
        },
        ..photorig_meta::PhotoMetadata::default()
    };
    let write = |name: &str, metadata| {
        photorig_meta::write_photo_metadata(&folder.path().join(name), &metadata).unwrap();
    };
    write("a.jpg", described("Away fans arrive", &["bus"]));
    write("b.jpg", described("Kickoff", &["Derby", "stadium"]));
    let mut app = open(&folder);

    app.command_key('f');
    app.type_text("derby");
    app.wait_until("the keyword on disk", |state| {
        state.browsing.order().len() == 1
    });

    assert_eq!(app.visible_names(), ["b.jpg"]);
    app.runtime.update(|state, transaction| {
        state.browsing.search_field_mut().text = "away".into();
        state.filter_by_search_field(transaction);
    });
    app.settle();
    assert_eq!(app.visible_names(), ["a.jpg"]);
}

#[test]
fn search_also_finds_the_city_headline_and_credit_saved_beside_the_photos() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON D5", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON D5", "2026:12:01 10:00:02"),
    ]);
    let write = |name: &str, fields: photorig_core::MetadataFields| {
        let metadata = photorig_meta::PhotoMetadata {
            fields,
            ..photorig_meta::PhotoMetadata::default()
        };
        photorig_meta::write_photo_metadata(&folder.path().join(name), &metadata).unwrap();
    };
    write(
        "a.jpg",
        photorig_core::MetadataFields {
            city: Some("Göteborg".into()),
            ..photorig_core::MetadataFields::default()
        },
    );
    write(
        "b.jpg",
        photorig_core::MetadataFields {
            headline: Some("Late winner".into()),
            ..photorig_core::MetadataFields::default()
        },
    );
    write(
        "c.jpg",
        photorig_core::MetadataFields {
            credit_line: Some("Reuters".into()),
            ..photorig_core::MetadataFields::default()
        },
    );
    let mut app = open(&folder);
    app.command_key('f');

    for (searched, found) in [
        ("GÖTEBORG", "a.jpg"),
        ("late win", "b.jpg"),
        ("reuters", "c.jpg"),
    ] {
        app.runtime.update(|state, transaction| {
            state.browsing.search_field_mut().text = searched.into();
            state.filter_by_search_field(transaction);
        });
        app.wait_until("the saved fields on disk", |state| {
            state.browsing.order().len() == 1
        });
        assert_eq!(app.visible_names(), [found], "{searched}");
    }
}

#[test]
fn plain_keys_type_into_the_search_field_and_return_hands_them_back() {
    let mut app = synthetic(40);
    app.click("nav-search");

    app.type_text("t");
    assert!(!app.state().photos.records()[0].tagged);
    assert_eq!(app.state().browsing.search().edit().text, "t");
    app.key_with(Key::Backspace, rune::Mods::default());
    app.press(Key::Enter);
    app.type_text("t");

    assert!(app.state().photos.records()[0].tagged);
    assert_eq!(app.state().browsing.view_mode(), ViewMode::Grid);
}

#[test]
fn clicking_a_camera_shows_only_its_photos_until_clicked_again() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON D5", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ]);
    let mut app = open(&folder);
    assert!(app.shows_text("NIKON D5") && app.shows_text("NIKON Z 6"));

    app.click("camera0");
    assert_eq!(app.visible_names(), ["b.jpg"]);
    app.click("camera0");

    assert_eq!(app.state().browsing.order().len(), 3);
}

#[test]
fn sorts_by_capture_time_first_and_by_name_from_the_sort_menu() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:09"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:05"),
    ]);
    let mut app = open(&folder);

    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg", "a.jpg"]);
    assert_eq!(
        app.state().photos.image_name(app.state().browsing.cursor()),
        "b.jpg"
    );
    app.choose_sort("sort-filename");

    assert_eq!(app.visible_names(), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(app.saved_settings().contains("sort = \"filename\""));
}

#[test]
fn the_counts_follow_tagging_and_the_tags_found_on_disk() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ]);
    let tagged_on_disk = photorig_meta::PhotoMetadata {
        tagged: true,
        ..photorig_meta::PhotoMetadata::default()
    };
    photorig_meta::write_photo_metadata(&folder.path().join("a.jpg"), &tagged_on_disk).unwrap();
    let mut app = open(&folder);

    app.wait_until("the tag on disk", |state| {
        state.photos.counts().tagged_in_scope == 1
    });
    app.click("c1");
    app.type_text("t");

    assert_eq!(app.state().photos.counts().tagged, 2);
    assert_eq!(app.state().photos.counts().in_scope, 3);
    assert_eq!(app.state().photos.counts().by_camera["NIKON Z 6"], 2);
    app.type_text("t");
    assert_eq!(app.state().photos.counts().tagged, 1);
}
