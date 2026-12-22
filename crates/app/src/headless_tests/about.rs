use rune::Key;

use super::*;
use crate::build_info;
use crate::notices::{PartGroup, third_party_parts};
use crate::state::{SettingsTab, ShownLicence};

fn open_about() -> Harness {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-about");
    app
}

fn text_of(app: &Harness, key: &str) -> String {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
        .unwrap_or_else(|| panic!("no text element {key:?}"))
}

fn rect(app: &Harness, key: &str) -> [f32; 4] {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"))
        .rect
}

fn lists(app: &Harness, key: &str) -> bool {
    (app.runtime.elements().iter()).any(|element| element.key.as_deref() == Some(key))
}

fn index_of_part(name: &str) -> usize {
    third_party_parts()
        .iter()
        .position(|part| part.name == name)
        .unwrap_or_else(|| panic!("{name} is not in the notices"))
}

#[test]
fn about_shows_the_version_the_copyright_and_the_gpl_first() {
    let app = open_about();

    assert!(app.shows_text(&build_info::version_with_commit()));
    assert!(app.shows_text("Copyright © 2026 Filip Kauffeldt"));
    assert!(app.shows_text("Licensed under GPL-3.0-or-later"));
    assert_eq!(
        app.state().overlay.settings_window().unwrap().about.shown,
        ShownLicence::PhotoRig
    );
    assert_eq!(text_of(&app, "shown-licence-title"), "PhotoRig");
    assert!(text_of(&app, "licence-text-body").starts_with("GNU GENERAL PUBLIC LICENSE"));
}

fn source_link_is_focused(app: &Harness) -> bool {
    (app.runtime.elements().iter())
        .any(|element| element.key.as_deref() == Some("about-source-code") && element.focused)
}

fn tab_to_the_source_link(app: &mut Harness) {
    for _ in 0..40 {
        if source_link_is_focused(app) {
            return;
        }
        app.press(Key::Tab);
    }
    panic!("tab never reached the source code link");
}

#[test]
fn about_shows_a_source_code_link_under_the_licence() {
    let app = open_about();

    let link = (app.runtime.elements().into_iter())
        .find(|element| element.key.as_deref() == Some("about-source-code"))
        .expect("the source code link");
    assert_eq!(link.role, "link");
    assert_eq!(link.label.as_deref(), Some("Source code"));
    assert!(app.shows_text("Source code"));
    assert!(rect(&app, "about-source-code")[1] > app.position("about-version").1);
}

#[test]
fn clicking_the_source_code_link_asks_to_open_this_builds_commit() {
    let mut app = open_about();

    app.click("about-source-code");

    assert_eq!(
        app.runtime.take_url_requests(),
        [build_info::source_code_url()]
    );
}

#[test]
fn the_source_code_link_opens_from_the_keyboard() {
    let mut app = open_about();

    tab_to_the_source_link(&mut app);
    app.press(Key::Enter);

    assert_eq!(
        app.runtime.take_url_requests(),
        [build_info::source_code_url()]
    );
}

#[test]
fn about_is_the_last_tab_and_down_reaches_it() {
    let mut app = synthetic(5);
    app.command_key(',');

    for _ in 0..8 {
        app.press(Key::Down);
    }

    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::About
    );
}

#[test]
fn the_list_starts_with_photorig_then_the_fonts_with_their_count() {
    let app = open_about();

    assert!(lists(&app, "licence-photorig"));
    assert!(lists(&app, "licence-heading-fonts"));
    let fonts = (third_party_parts().iter())
        .filter(|part| part.group == PartGroup::Fonts)
        .count();
    assert!(app.shows_text(&fonts.to_string()));
}

#[test]
fn the_filter_narrows_the_list_and_a_click_shows_that_licence() {
    let mut app = open_about();
    let serde_json = index_of_part("serde_json");
    let part = &third_party_parts()[serde_json];

    app.click("licence-filter");
    app.type_text("serde_json");
    app.click(&format!("licence-serde_json-{}", part.version));

    assert!(!lists(&app, "licence-photorig"));
    assert!(!lists(&app, "licence-heading-fonts"));
    assert!(lists(&app, "licence-heading-libraries"));
    assert_eq!(
        app.state().overlay.settings_window().unwrap().about.shown,
        ShownLicence::ThirdParty(serde_json)
    );
    assert_eq!(
        text_of(&app, "shown-licence-title"),
        format!("serde_json {}", part.version)
    );
    assert!(text_of(&app, "licence-text-body").contains("Permission is hereby granted"));
}

#[test]
fn the_part_list_stays_inside_the_dialog_and_scrolls() {
    let mut app = open_about();
    let [_, dialog_top, _, dialog_height] = rect(&app, "settings");
    let [left, list_top, width, list_height] = rect(&app, "licence-list");
    assert!(list_top + list_height <= dialog_top + dialog_height);
    let photorig_before = app.position("licence-photorig");

    app.runtime.wheel_xy(
        left + width / 2.0,
        list_top + list_height / 2.0,
        0.0,
        -300.0,
    );
    app.settle();

    let photorig_after = app.runtime.find("licence-photorig");
    assert!(photorig_after.is_none_or(|(_, y)| y < photorig_before.1));
}

#[test]
fn the_update_controls_have_a_place_above_the_licences() {
    let app = open_about();

    let [_, controls_top, _, _] = rect(&app, "update-controls");
    let [_, licences_top, _, _] = rect(&app, "licences");

    assert!(controls_top < licences_top);
}
