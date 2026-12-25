use std::cell::RefCell;
use std::rc::Rc;

use super::zoom::single_view_of_a_decoded_photo_over_four_times_the_stage;
use super::*;
use crate::facts::tests::jpeg_taken_with;
use crate::state::JobProgress;

fn rects(app: &Harness, keys: &[&str]) -> Vec<(String, [f32; 4])> {
    keys.iter()
        .map(|&key| (key.to_owned(), rect_of(app, key)))
        .collect()
}

const HEADER_CONTROLS: [&str; 7] = [
    "library",
    "filter-tagged",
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
    "filter-tagged",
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

    app.choose_sort("sort-filename");
    assert_eq!(rects(&app, &controls), by_capture_time);

    app.choose_sort("sort-reverse-order");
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
    let mut app = single_view_of_a_decoded_photo_over_four_times_the_stage();
    app.type_text("z");
    assert!(app.shows_text("100 %"));
    let at_full_size = rects(&app, &["zoom-level", "auto-advance", "counts"]);

    while app
        .state()
        .browsing
        .zoomed_level()
        .is_some_and(|level| level > 0.26)
    {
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
fn the_footer_fits_the_short_window_with_a_hidden_count_and_a_running_job() {
    let folder = tempfile::tempdir().unwrap();
    for index in 0..12 {
        let taken = format!("2026:12:01 10:00:{index:02}");
        std::fs::write(
            folder.path().join(format!("photo{index}.jpg")),
            jpeg_taken_with("NIKON Z 6", &taken, 1),
        )
        .unwrap();
    }
    for name in [
        "a.WEBP", "b.WEBP", "c.WEBP", "d.CRW", "e.CRW", "f.X3F", "g.X3F", "h.GPR", "i.AVIF",
        "j.GIF", "k.RWL", "l.BMP",
    ] {
        std::fs::write(folder.path().join(name), b"").unwrap();
    }
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), SHORT_WINDOW);
    let started = Rc::new(RefCell::new(None));
    let slot = started.clone();
    app.runtime.update(move |state, _| {
        *slot.borrow_mut() = Some(state.batch_jobs.start(
            "Exporting to a folder with a remarkably long name that keeps going and going",
            JobProgress::Determinate {
                done: 42,
                total: 240,
            },
            true,
        ));
    });
    app.settle();
    let _job = started.take().expect("the job started");

    let [footer_left, _, footer_width, _] = rect_of(&app, "footer");
    assert_inside_window("footer", rect_of(&app, "footer"));
    let footer_right = footer_left + footer_width;
    let anchors = [
        "batch-progress-slot",
        "counts",
        "files-not-shown",
        "auto-advance",
        "view-control",
    ]
    .map(|key| (key, rect_of(&app, key)));
    for (key, [left, _, width, _]) in anchors {
        assert!(
            left >= footer_left && left + width <= footer_right && width > 0.0,
            "{key} at {left} + {width} leaves the footer at {footer_left} + {footer_right}"
        );
    }
    let mut by_left = anchors;
    by_left.sort_by(|(_, first), (_, second)| first[0].total_cmp(&second[0]));
    for pair in by_left.windows(2) {
        let [(first_key, first), (second_key, second)] = pair else {
            continue;
        };
        assert!(
            first[0] + first[2] <= second[0] + 0.5,
            "{first_key} overlaps {second_key}"
        );
    }
    assert!(app.shows_text("12 not shown"));
}
