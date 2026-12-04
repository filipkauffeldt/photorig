use super::*;

fn rects(app: &Harness, keys: &[&str]) -> Vec<(String, [f32; 4])> {
    keys.iter()
        .map(|&key| (key.to_owned(), rect_of(app, key)))
        .collect()
}

const HEADER_CONTROLS: [&str; 7] = [
    "library",
    "filter-tags",
    "filter-no-label",
    "sort",
    "view-switcher",
    "toggle-metadata",
    "header",
];

fn assert_inside_the_header(app: &Harness, key: &str) {
    let [header_left, _, header_width, _] = rect_of(app, "header");
    let [left, _, width, _] = rect_of(app, key);
    assert!(
        left >= header_left && left + width <= header_left + header_width,
        "{key} at {left} + {width} leaves the header at {header_left} + {header_width}"
    );
}

#[test]
fn the_camera_chip_comes_and_goes_without_moving_the_header_controls() {
    let mut app = synthetic(40);
    let without_the_chip = rects(&app, &HEADER_CONTROLS);
    let folder_name = rect_of(&app, "folder-name");

    app.click("camera0");

    assert!(app.shows("filter-camera"));
    assert_eq!(rects(&app, &HEADER_CONTROLS), without_the_chip);
    assert_eq!(rect_of(&app, "folder-name"), folder_name);
    app.click("filter-camera");
    assert!(!app.shows("filter-camera"));
    assert_eq!(rects(&app, &HEADER_CONTROLS), without_the_chip);
}

const RIGHT_OF_THE_TITLE: [&str; 5] = [
    "filter-tags",
    "filter-no-label",
    "sort",
    "view-switcher",
    "toggle-metadata",
];

#[test]
fn opening_search_takes_the_breadcrumbs_place_and_moves_nothing_else() {
    let mut app = synthetic(40);
    app.click("camera0");
    let chip_and_controls = [&RIGHT_OF_THE_TITLE[..], &["filter-camera", "header"]].concat();
    let before = rects(&app, &chip_and_controls);
    let breadcrumb_left = rect_of(&app, "library")[0];

    app.click("nav-search");

    assert!(!app.shows("library"));
    assert_eq!(rects(&app, &chip_and_controls), before);
    assert_eq!(rect_of(&app, "search")[0], breadcrumb_left);
    assert_inside_the_header(&app, "close-search");
    app.click("close-search");
    assert!(app.shows("library"));
    assert_eq!(rects(&app, &chip_and_controls), before);
}

#[test]
fn the_search_field_keeps_its_size_with_focus_and_text() {
    let mut app = synthetic(40);
    app.command_key('f');
    let focused_and_empty = rects(&app, &["search", "close-search"]);
    assert_eq!(focused_and_empty[0].1[2], crate::theme::size::SEARCH_FIELD);

    app.type_text("a very long search that cannot fit inside the field at all");
    assert_eq!(rects(&app, &["search", "close-search"]), focused_and_empty);
    app.press(rune::Key::Enter);

    assert_eq!(rects(&app, &["search", "close-search"]), focused_and_empty);
}

#[test]
fn switching_the_sort_order_moves_nothing_in_the_header() {
    let mut app = synthetic(40);
    let controls = [&RIGHT_OF_THE_TITLE[..], &["library", "folder-name"]].concat();
    let by_capture_time = rects(&app, &controls);

    app.click("sort");

    assert_eq!(rects(&app, &controls), by_capture_time);
}

#[test]
fn a_long_folder_name_is_cut_short_instead_of_pushing_the_header_controls() {
    let short = synthetic(5);
    let controls = rects(&short, &RIGHT_OF_THE_TITLE);
    let mut long = synthetic(5);

    long.runtime.update(|state, transaction| {
        state.folder.name = "2026-12-01 Cup final, second leg, away end and mixed zone".into();
        transaction.instant();
    });
    long.settle();

    assert_eq!(rects(&long, &RIGHT_OF_THE_TITLE), controls);
    assert_inside_the_header(&long, "folder-name");
}

fn right_edge(app: &Harness, key: &str) -> f32 {
    let [left, _, width, _] = rect_of(app, key);
    left + width
}

fn footer_anchors(app: &Harness) -> (Vec<(String, [f32; 4])>, f32) {
    (
        rects(app, &["footer", "auto-advance", "view-control"]),
        right_edge(app, "counts"),
    )
}

#[test]
fn the_zoom_percentage_keeps_its_place_as_its_digits_change() {
    let mut app = synthetic(20);
    app.type_text("e");
    app.type_text("z");
    assert!(app.shows_text("100 %"));
    let at_full_size = rects(&app, &["zoom-level", "auto-advance", "counts"]);

    while app.state().zoomed_level().is_some_and(|level| level > 0.26) {
        app.command_key('-');
    }

    assert!(app.shows_text("25 %"));
    assert_eq!(
        rects(&app, &["zoom-level", "auto-advance", "counts"]),
        at_full_size
    );
}

#[test]
fn the_footer_controls_stay_put_between_grid_single_zoom_and_compare() {
    let mut app = synthetic(20);
    let in_the_grid = footer_anchors(&app);

    app.type_text("e");
    assert_eq!(footer_anchors(&app), in_the_grid);
    app.type_text("z");
    assert_eq!(footer_anchors(&app), in_the_grid);
    app.type_text("v");

    assert_eq!(footer_anchors(&app), in_the_grid);
}

#[test]
fn the_footer_controls_stay_put_while_the_counts_grow() {
    let mut app = synthetic(120);
    let one_selected = footer_anchors(&app);
    let counts_width = rect_of(&app, "counts")[2];

    app.command_key('a');
    app.type_text("t");

    assert!(rect_of(&app, "counts")[2] > counts_width);
    assert_eq!(footer_anchors(&app), one_selected);
}

#[test]
fn a_long_folder_path_is_cut_short_instead_of_pushing_the_footer_controls() {
    let mut app = synthetic(5);
    let controls = footer_anchors(&app);

    app.runtime.update(|state, transaction| {
        state.folder.display_path = "~/Pictures/2026/".repeat(12);
        transaction.instant();
    });
    app.settle();

    assert_eq!(footer_anchors(&app), controls);
}
