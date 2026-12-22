use photorig_core::Action;
use rune::Tx;

use super::*;
use crate::theme::size;

const CONTROLS_THAT_NEED_PHOTOS: [&str; 7] = [
    "nav-search",
    "mark-filters",
    "sort",
    "view-switcher",
    "toggle-metadata",
    "auto-advance",
    "view-control",
];

fn empty_library() -> Harness {
    launch(Options::default())
}

fn empty_folder() -> (TempDir, Harness) {
    let folder = tempfile::tempdir().unwrap();
    let app = open(&folder);
    (folder, app)
}

fn opacities(app: &Harness) -> Vec<(&'static str, f32)> {
    CONTROLS_THAT_NEED_PHOTOS
        .map(|key| (key, app.opacity_of(key)))
        .to_vec()
}

fn all_at(opacity: f32) -> Vec<(&'static str, f32)> {
    CONTROLS_THAT_NEED_PHOTOS.map(|key| (key, opacity)).to_vec()
}

#[derive(Debug, PartialEq)]
struct Choices {
    saved_settings: Option<String>,
    marks_filtered: bool,
    searching: bool,
    view: String,
    auto_advance: bool,
    metadata_panel: bool,
    thumbnails: f32,
}

fn choices(app: &Harness) -> Choices {
    app.wait_for_the_settings_to_be_written();
    let state = app.state();
    Choices {
        saved_settings: std::fs::read_to_string(app.config_file("settings.toml")).ok(),
        marks_filtered: state.browsing.filter().filters_marks(),
        searching: state.browsing.search().is_open(),
        view: format!("{:?}", state.browsing.view_mode()),
        auto_advance: state.settings.general.auto_advance,
        metadata_panel: state.settings.panels.metadata,
        thumbnails: state.settings.general.thumbnails_per_row.size_fraction(),
    }
}

#[test]
fn the_controls_that_need_photos_are_greyed_out_without_a_folder() {
    let app = empty_library();

    assert_eq!(opacities(&app), all_at(size::DISABLED));
    assert_eq!(app.opacity_of("nav-ingest"), 1.0);
    assert_eq!(app.opacity_of("nav-uploads"), 1.0);
}

#[test]
fn they_are_greyed_out_in_a_folder_without_photos_too() {
    let (_folder, app) = empty_folder();

    assert_eq!(opacities(&app), all_at(size::DISABLED));
}

#[test]
fn they_are_at_full_strength_once_there_are_photos() {
    let app = synthetic(5);

    assert_eq!(opacities(&app), all_at(1.0));
}

#[test]
fn clicking_the_greyed_out_controls_does_nothing() {
    let mut app = empty_library();
    let untouched = choices(&app);

    for key in [
        "nav-search",
        "filter-tags",
        "filter-tagged",
        "filter-star-3",
        "filter-red",
        "sort",
        "toggle-metadata",
        "auto-advance",
        "view-control",
    ] {
        app.click(key);
        assert_eq!(choices(&app), untouched, "after clicking {key}");
    }
    for view in ["Single", "Compare"] {
        app.click_view(view);
        assert_eq!(choices(&app), untouched, "after clicking {view}");
    }
}

#[test]
fn resting_on_a_greyed_out_control_shows_no_hover() {
    let mut app = empty_library();
    for key in ["filter-red", "sort", "toggle-metadata"] {
        let resting_fill = app.fill_of(key);
        let (x, y) = app.position(key);

        app.runtime.pointer_move(x, y);
        for _ in 0..180 {
            app.runtime.frame(1.0 / 60.0);
        }

        assert_eq!(app.fill_of(key), resting_fill, "{key}");
        assert_eq!(app.runtime.help_tooltip(), None, "{key}");
    }
}

#[test]
fn the_keys_for_the_greyed_out_controls_do_nothing() {
    let mut app = empty_library();
    let untouched = choices(&app);

    app.command_key('f');
    assert_eq!(choices(&app), untouched);

    for action in [
        Action::Search,
        Action::GridView,
        Action::OpenLoupe,
        Action::SingleView,
        Action::CompareView,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ToggleAutoAdvance,
        Action::ToggleMetadataSidebar,
    ] {
        app.runtime.update(|state, _| {
            assert!(!state.apply(action, &mut Tx::default()), "{action:?}");
        });
        app.settle();
        assert_eq!(choices(&app), untouched, "after {action:?}");
    }
}

#[test]
fn nothing_moves_when_the_first_folder_is_opened() {
    let anchored = [
        "header",
        "library",
        "mark-filters",
        "sort",
        "view-switcher",
        "toggle-metadata",
        "footer",
        "auto-advance",
        "view-control",
        "nav-ingest",
        "nav-search",
        "nav-uploads",
    ];
    let rects = |app: &Harness| anchored.map(|key| (key, rect_of(app, key)));
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = empty_library();
    let before = rects(&app);

    app.runtime
        .update(|state, transaction| state.open_folder(folder.path(), transaction));
    app.wait_until("the photo", |state| state.photos.photo_count() == 1);

    assert_eq!(rects(&app), before);
    assert_eq!(opacities(&app), all_at(1.0));
}

fn panels(app: &Harness) -> (bool, bool) {
    let shown = &app.state().settings.panels;
    (shown.sidebar, shown.metadata)
}

#[test]
fn tab_hides_and_shows_only_the_sidebar_without_photos() {
    let (_folder, empty_folder) = empty_folder();
    for mut app in [empty_library(), empty_folder] {
        app.press(rune::Key::Tab);
        assert_eq!(panels(&app), (false, true));
        assert!(!app.shows("sidebar"));

        app.press(rune::Key::Tab);

        assert_eq!(panels(&app), (true, true));
        assert!(app.shows("sidebar"));
    }
}

#[test]
fn tab_brings_the_sidebar_back_without_photos_and_leaves_a_hidden_metadata_panel_hidden() {
    let mut app = synthetic(5);
    app.press(rune::Key::Tab);
    app.runtime
        .update(|state, transaction| state.close_open_folder(transaction));
    app.settle();
    assert!(app.state().library_is_empty());

    app.press(rune::Key::Tab);

    assert_eq!(panels(&app), (true, false));
    assert!(app.saved_settings().contains("metadata = false"));
}
