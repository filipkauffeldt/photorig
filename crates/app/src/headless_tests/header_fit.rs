use rune::Key;

use super::metadata::{fields_of, set_headline_and_city};
use super::*;
use crate::state::Overlay;
use crate::theme::size;

const NARROW: f32 = 1100.0;
const ROOMY: f32 = 1440.0;
const WIDTHS: [f32; 4] = [NARROW, 1280.0, ROOMY, 1920.0];
const LONG_FOLDER: &str = "2026-12-01 Cup final, second leg, away end and mixed zone";

const FOLDED_HEADER: [&str; 7] = [
    "library",
    "folder-name",
    "filter-button",
    "sort",
    "view-switcher",
    "toggle-metadata",
    "header",
];

fn window_of(width: f32) -> Harness {
    let options = Options {
        synthetic_count: 24,
        ..Options::default()
    };
    launch_in_a_window(options, tempfile::tempdir().unwrap(), (width, 800.0))
}

fn resize_window(app: &mut Harness, width: f32) {
    app.runtime.set_viewport((width, 800.0), 1.0);
    app.settle();
}

fn name_the_folder(app: &mut Harness, name: &str) {
    let name = name.to_owned();
    app.runtime.update(|state, transaction| {
        state.folder.name = name;
        transaction.instant();
    });
    app.settle();
}

fn drag_sidebar_edge(app: &mut Harness, distance: f32) {
    let (x, y) = app.position("resize-sidebar");
    app.runtime.pointer_move(x, y);
    app.runtime.pointer_down(x, y);
    app.runtime.pointer_move(x + distance / 2.0, y);
    app.runtime.pointer_move(x + distance, y);
    app.runtime.pointer_up(x + distance, y);
    app.settle();
}

pub(super) fn tooltip_over(app: &mut Harness, (x, y): (f32, f32)) -> Option<String> {
    app.runtime.pointer_move(0.0, 0.0);
    app.settle();
    app.runtime.pointer_move(x, y);
    for _ in 0..180 {
        app.runtime.frame(1.0 / 60.0);
    }
    app.runtime
        .help_tooltip()
        .map(|(shown, _)| shown.to_owned())
}

fn filters_are_folded(app: &Harness) -> bool {
    let folded = app.shows("filter-button");
    assert_ne!(
        folded,
        app.shows("mark-filters"),
        "the header shows the filters exactly one way"
    );
    folded
}

fn right_edge(app: &Harness, key: &str) -> f32 {
    let [left, _, width, _] = rect_of(app, key);
    left + width
}

fn filter_count(app: &Harness) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("filter-count"))
        .and_then(|element| element.text)
}

fn rects(app: &Harness, keys: &[&str]) -> Vec<(String, [f32; 4])> {
    keys.iter()
        .map(|&key| (key.to_owned(), rect_of(app, key)))
        .collect()
}

fn view_segments(app: &Harness) -> Vec<String> {
    let [left, top, width, height] = rect_of(app, "view-switcher");
    app.runtime
        .elements()
        .into_iter()
        .filter(|element| {
            let [x, y, ..] = element.rect;
            element.role == "radio" && x >= left && x < left + width && y >= top && y < top + height
        })
        .filter_map(|element| element.label)
        .collect()
}

fn assert_the_title_is_whole(app: &Harness, library_width: f32, situation: &str) {
    let [_, _, width, _] = rect_of(app, "library");
    assert_eq!(width, library_width, "\"Library\" is cut {situation}");
    let breadcrumb_ends = right_edge(app, "breadcrumb");
    assert!(
        right_edge(app, "library") <= breadcrumb_ends,
        "\"Library\" leaves the breadcrumb {situation}"
    );
    assert!(
        right_edge(app, "folder-name") <= breadcrumb_ends,
        "the folder name leaves the breadcrumb {situation}"
    );
    let refresh = rect_of(app, "refresh-folder");
    assert!(
        refresh[0] >= right_edge(app, "folder-name"),
        "the refresh button overlaps the folder name {situation}"
    );
    assert!(
        right_edge(app, "refresh-folder") <= breadcrumb_ends,
        "the refresh button leaves the breadcrumb {situation}"
    );
    assert_eq!(
        refresh[2],
        size::REFRESH_BUTTON,
        "the refresh button is squeezed {situation}"
    );
    let folder_width = rect_of(app, "folder-name")[2];
    assert!(
        folder_width >= size::CRUMB_FOLDER_MIN - 1.0,
        "the folder name has only {folder_width} {situation}"
    );
}

fn assert_the_controls_follow_the_breadcrumb_inside_the_header(app: &Harness, situation: &str) {
    let filters = match filters_are_folded(app) {
        true => "filter-button",
        false => "mark-filters",
    };
    let mut previous_end = right_edge(app, "breadcrumb");
    for key in [filters, "sort", "view-switcher", "toggle-metadata"] {
        let left = rect_of(app, key)[0];
        assert!(
            left >= previous_end,
            "{key} at {left} overlaps what ends at {previous_end} {situation}"
        );
        previous_end = right_edge(app, key);
    }
    assert!(
        previous_end <= right_edge(app, "header"),
        "the controls leave the header {situation}"
    );
}

fn library_width() -> f32 {
    rect_of(&window_of(1920.0), "library")[2]
}

#[test]
fn the_refresh_button_is_in_the_header_at_every_width_and_only_with_a_folder() {
    for width in [NARROW, 1280.0, 1920.0] {
        let app = window_of(width);

        assert!(app.shows("refresh-folder"), "no refresh button at {width}");
        assert!(right_edge(&app, "refresh-folder") <= right_edge(&app, "breadcrumb"));
    }
    let empty = launch_in_a_window(
        Options::default(),
        tempfile::tempdir().unwrap(),
        (NARROW, 800.0),
    );
    assert!(!empty.shows("refresh-folder"));
}

#[test]
fn the_view_switcher_shows_icons_with_labels_at_every_width() {
    for width in WIDTHS {
        let app = window_of(width);

        assert_eq!(view_segments(&app), ["Grid", "Single", "Compare"]);
        for word in ["Grid", "Single", "Compare"] {
            assert!(!app.shows_text(word), "{word} is written out at {width}");
        }
    }
}

#[test]
fn hovering_a_view_names_it() {
    let mut app = window_of(ROOMY);

    for name in ["Grid", "Single", "Compare"] {
        let segment = app.labelled("radio", name);
        assert_eq!(tooltip_over(&mut app, segment).as_deref(), Some(name));
    }
}

#[test]
fn the_filters_fold_only_when_the_header_runs_out_of_width() {
    for (width, folded) in WIDTHS.into_iter().zip([true, false, false, false]) {
        let app = window_of(width);

        assert_eq!(filters_are_folded(&app), folded, "at {width}");
    }
}

#[test]
fn the_sort_name_gives_way_before_the_filters_fold() {
    let app = window_of(1200.0);

    assert!(!filters_are_folded(&app));
    assert!(!app.shows_text("Capture time"));
    assert!(app.shows("detail-filter-button"));
}

fn text_is_cut_inside(app: &Harness, key: &str) -> bool {
    let [left, top, width, height] = rect_of(app, key);
    app.runtime.elements().into_iter().any(|element| {
        let [x, y, ..] = element.rect;
        element.text_cut && x >= left && x < left + width && y >= top && y < top + height
    })
}

#[test]
fn the_sort_becomes_an_icon_before_the_folder_name_or_the_camera_chip_is_cut() {
    let mut app = window_of(ROOMY);
    name_the_folder(&mut app, "2026-12-01 Match day");
    app.click("camera0");
    let mut written_out = Vec::new();

    for width in (1000..=1920).step_by(4) {
        resize_window(&mut app, width as f32);

        if app.shows_text("Capture time") {
            written_out.push(width);
            for key in ["folder-name", "filter-camera"] {
                assert!(!text_is_cut_inside(&app, key), "{key} is cut at {width}");
            }
        }
    }

    assert_eq!(written_out.last(), Some(&1920));
    assert!(!written_out.contains(&1100));
}

#[test]
fn the_filters_return_when_there_is_room_again() {
    let mut app = window_of(ROOMY);

    resize_window(&mut app, NARROW);
    assert!(filters_are_folded(&app));
    resize_window(&mut app, ROOMY);

    assert!(!filters_are_folded(&app));
}

#[test]
fn dragging_the_sidebar_wider_folds_the_filters_and_dragging_it_back_unfolds_them() {
    let mut app = window_of(1280.0);

    drag_sidebar_edge(&mut app, 188.0);
    assert!(filters_are_folded(&app));
    drag_sidebar_edge(&mut app, -188.0);

    assert!(!filters_are_folded(&app));
}

#[test]
fn library_and_the_folder_name_stay_whole_at_every_width() {
    let library_width = library_width();
    let mut app = window_of(ROOMY);
    name_the_folder(&mut app, LONG_FOLDER);

    for width in (1000..=1920).step_by(4) {
        resize_window(&mut app, width as f32);

        let situation = format!("in a window {width} wide");
        assert_the_title_is_whole(&app, library_width, &situation);
        assert_the_controls_follow_the_breadcrumb_inside_the_header(&app, &situation);
    }
}

#[test]
fn the_title_stays_whole_with_the_widest_sidebar() {
    let library_width = library_width();
    for width in WIDTHS {
        let mut app = window_of(width);
        name_the_folder(&mut app, LONG_FOLDER);

        drag_sidebar_edge(&mut app, 900.0);

        let situation = format!("with the widest sidebar in a window {width} wide");
        assert_the_title_is_whole(&app, library_width, &situation);
        assert_the_controls_follow_the_breadcrumb_inside_the_header(&app, &situation);
    }
}

#[test]
fn the_title_stays_whole_beside_the_sidebar_toggle_when_the_sidebar_is_hidden() {
    let library_width = library_width();
    let mut app = window_of(ROOMY);
    name_the_folder(&mut app, LONG_FOLDER);
    app.command_key('b');

    for width in (760..=1200).step_by(4) {
        resize_window(&mut app, width as f32);

        let situation = format!("without a sidebar in a window {width} wide");
        assert!(right_edge(&app, "toggle-sidebar") <= rect_of(&app, "library")[0]);
        assert_the_title_is_whole(&app, library_width, &situation);
        assert_the_controls_follow_the_breadcrumb_inside_the_header(&app, &situation);
    }
}

#[test]
fn a_camera_chip_fits_at_every_width_without_folding_or_moving_the_other_controls() {
    let library_width = library_width();
    let mut app = window_of(ROOMY);
    name_the_folder(&mut app, LONG_FOLDER);

    for width in (1000..=1440).step_by(8) {
        resize_window(&mut app, width as f32);
        let folded = filters_are_folded(&app);
        let controls = ["library", "view-switcher", "toggle-metadata"];
        let before = rects(&app, &controls);

        app.click("camera0");

        let situation = format!("with a camera chip in a window {width} wide");
        assert_eq!(filters_are_folded(&app), folded, "{situation}");
        assert_eq!(rects(&app, &controls), before, "{situation}");
        assert_the_title_is_whole(&app, library_width, &situation);
        let chip = rect_of(&app, "filter-camera");
        assert!(
            chip[2] >= size::CAMERA_CHIP_MIN - 1.0,
            "{chip:?} {situation}"
        );
        assert_the_controls_follow_the_breadcrumb_inside_the_header(&app, &situation);
        assert!(right_edge(&app, "filter-camera") <= rect_of(&app, "sort")[0]);
        app.click("filter-camera");
    }
}

#[test]
fn a_shortened_camera_chip_names_its_camera_on_hover() {
    let mut app = window_of(1240.0);
    name_the_folder(&mut app, LONG_FOLDER);
    app.click("camera0");
    let camera = app.state().browsing.filter().camera.clone().unwrap();
    let chip = app.position("filter-camera");

    assert_eq!(tooltip_over(&mut app, chip), Some(camera));
}

#[test]
fn the_search_field_fits_beside_a_camera_chip_at_every_width_without_moving_anything() {
    let mut app = window_of(ROOMY);
    app.click("camera0");

    for width in (1000..=1440).step_by(8) {
        resize_window(&mut app, width as f32);
        let controls = ["sort", "view-switcher", "toggle-metadata"];
        let before = rects(&app, &controls);

        app.command_key('f');

        let situation = format!("in a window {width} wide");
        assert_eq!(rects(&app, &controls), before, "{situation}");
        assert!(
            right_edge(&app, "close-search") <= rect_of(&app, "filter-camera")[0],
            "the search field runs into the camera chip {situation}"
        );
        assert!(right_edge(&app, "filter-camera") <= rect_of(&app, "sort")[0]);
        app.press(Key::Escape);
    }
}

#[test]
fn the_written_out_filters_stay_inside_their_row() {
    let app = window_of(ROOMY);

    assert!(right_edge(&app, "filter-clear-space") <= right_edge(&app, "mark-filters"));
    assert!(right_edge(&app, "mark-filters") <= rect_of(&app, "sort")[0]);
}

#[test]
fn a_notice_can_be_undone_while_the_filter_popover_is_open() {
    let mut app = window_of(NARROW);
    set_headline_and_city(&mut app, 0, "Before", "Leipzig");
    app.click("c1");
    set_headline_and_city(&mut app, 1, "Mine", "Bonn");
    app.click("previous-metadata");
    app.click("filter-button");

    app.click_text("Undo");

    assert_eq!(fields_of(&app, 1).headline.as_deref(), Some("Mine"));
    assert!(matches!(app.state().overlay.top, Overlay::Filters));
}

#[test]
fn the_filter_button_opens_the_same_filters_in_a_popover() {
    let mut app = window_of(NARROW);
    app.click("c1");
    app.type_text("t");
    assert!(!app.shows("filter-tagged"));

    app.click("filter-button");
    app.click("filter-tagged");

    assert_eq!(app.state().browsing.order().visible(), [1]);
    assert!(app.shows("filter-popover"));
    app.click("filter-clear");
    assert_eq!(app.state().browsing.order().len(), 24);
}

#[test]
fn every_filter_row_is_inside_the_popover() {
    let mut app = window_of(NARROW);

    app.click("filter-button");

    let [left, top, width, height] = rect_of(&app, "filter-popover");
    for key in [
        "filter-tagged",
        "filter-rejected",
        "filter-star-1",
        "filter-star-5",
        "filter-rating-0",
        "filter-rating-5",
        "filter-red",
        "filter-no-label",
    ] {
        let [x, y, key_width, key_height] = rect_of(&app, key);
        assert!(
            x >= left && x + key_width <= left + width,
            "{key} leaves the popover sideways"
        );
        assert!(
            y >= top && y + key_height <= top + height,
            "{key} leaves the popover"
        );
    }
}

#[test]
fn the_filter_button_counts_the_groups_in_use() {
    let mut app = window_of(NARROW);
    assert_eq!(filter_count(&app), None);
    app.click("filter-button");

    app.click("filter-star-1");
    assert_eq!(filter_count(&app).as_deref(), Some("1"));
    app.click("filter-star-2");
    assert_eq!(filter_count(&app).as_deref(), Some("1"));
    app.right_click("filter-red");
    app.click("filter-tagged");
    assert_eq!(filter_count(&app).as_deref(), Some("3"));
    app.click("filter-star-2");
    assert_eq!(filter_count(&app).as_deref(), Some("2"));
    app.click("filter-clear");

    assert_eq!(filter_count(&app), None);
}

#[test]
fn filters_set_in_the_wide_header_are_counted_once_it_folds() {
    let mut app = window_of(ROOMY);
    app.click("filter-red");
    app.click("filter-star-2");

    resize_window(&mut app, NARROW);

    assert_eq!(filter_count(&app).as_deref(), Some("2"));
}

#[test]
fn filtering_from_the_popover_moves_nothing_in_the_header_or_the_popover() {
    let mut app = window_of(NARROW);
    app.click("filter-button");
    let keys = [
        &FOLDED_HEADER[..],
        &["filter-popover", "filter-tagged", "filter-star-5"],
    ]
    .concat();
    let unfiltered = rects(&app, &keys);

    app.click("filter-star-1");
    app.click("filter-red");

    assert_eq!(filter_count(&app).as_deref(), Some("2"));
    assert_eq!(rects(&app, &keys), unfiltered);
}

#[test]
fn escape_or_a_press_outside_closes_the_filter_popover_and_keeps_the_filters() {
    let mut app = window_of(NARROW);
    app.click("filter-button");
    app.click("filter-star-1");

    app.press(Key::Escape);
    assert!(!app.shows("filter-popover"));
    app.click("filter-button");
    app.click_at((4.0, 4.0));

    assert!(!app.shows("filter-popover"));
    assert!(app.state().browsing.filter().filters_marks());
}

#[test]
fn the_popover_closes_for_good_when_the_filters_return_to_the_header() {
    let mut app = window_of(NARROW);
    app.click("filter-button");

    resize_window(&mut app, ROOMY);
    assert!(!app.shows("filter-popover"));
    assert!(matches!(app.state().overlay.top, Overlay::None));
    resize_window(&mut app, NARROW);

    assert!(!app.shows("filter-popover"));
}

#[test]
fn the_folded_sort_button_names_the_current_sort_on_hover_and_opens_the_sort_menu() {
    let mut app = window_of(NARROW);
    assert!(!app.shows_text("Capture time"));
    let sort = app.position("sort");
    assert_eq!(
        tooltip_over(&mut app, sort).as_deref(),
        Some("Capture time")
    );

    app.choose_sort("sort-filename");

    assert_eq!(tooltip_over(&mut app, sort).as_deref(), Some("Filename"));
    assert!(app.saved_settings().contains("sort = \"filename\""));

    app.choose_sort("sort-reverse-order");
    assert_eq!(
        tooltip_over(&mut app, sort).as_deref(),
        Some("Filename, reversed")
    );
}

#[test]
fn switching_the_sort_order_moves_nothing_in_the_folded_header() {
    let mut app = window_of(NARROW);
    let by_capture_time = rects(&app, &FOLDED_HEADER);

    app.choose_sort("sort-filename");
    assert_eq!(rects(&app, &FOLDED_HEADER), by_capture_time);

    app.choose_sort("sort-reverse-order");
    assert_eq!(rects(&app, &FOLDED_HEADER), by_capture_time);
}

#[test]
fn the_wide_header_writes_the_current_sort_out() {
    let app = window_of(ROOMY);

    assert!(app.shows_text("Capture time"));
}

#[test]
fn an_empty_library_cannot_open_the_filter_popover() {
    let mut app = launch_in_a_window(
        Options::default(),
        tempfile::tempdir().unwrap(),
        (NARROW, 800.0),
    );

    app.click("filter-button");

    assert!(!app.shows("filter-popover"));
}
