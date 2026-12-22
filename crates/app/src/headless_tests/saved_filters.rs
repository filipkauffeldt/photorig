use rune::WheelEvent;
use tempfile::TempDir;

use super::*;
use crate::saved_filters::{SavedFilter, SentFilter};
use crate::state::{Filter, SettingsTab, TagOption, UploadMark};

pub(super) fn open_display_tab(app: &mut Harness) {
    app.command_key(',');
    app.click(SettingsTab::Display.key());
}

fn scroll_display_settings(app: &mut Harness, distance: f32) {
    let (x, y) = app.position("display-settings");
    app.runtime
        .wheel_event(WheelEvent::new(0.0, distance).at(x, y).notch(true));
    app.settle();
}

fn scroll_display_settings_to(app: &mut Harness, key: &str) {
    scroll_display_settings(app, 2000.0);
    for _ in 0..40 {
        let [_, page_top, _, page_height] = rect_of(app, "display-settings");
        let [_, top, _, height] = rect_of(app, key);
        if top >= page_top && top + height <= page_top + page_height {
            return;
        }
        scroll_display_settings(app, -40.0);
    }
}

pub(super) fn click_in_display_settings(app: &mut Harness, key: &str) {
    scroll_display_settings_to(app, key);
    app.click(key);
}

fn folder_with_cameras_and_marks() -> (TempDir, Harness) {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:07 10:00:00"),
        ("b.jpg", "NIKON D5", "2026:12:07 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:07 10:00:02"),
        ("d.jpg", "NIKON Z 6", "2026:12:07 10:00:03"),
    ]);
    let mut app = open(&folder);
    app.wait_until("camera counts", |state| {
        state.photos.counts().by_camera.len() == 2
    });
    app.click("c0");
    app.type_text("t");
    app.type_text("5");
    app.click("c2");
    app.type_text("t");
    app.type_text("4");
    app.click("c3");
    app.type_text("3");
    let first_photo = app.state().photos.records()[0].path.clone();
    let failed_photo = app.state().photos.records()[3].path.clone();
    app.runtime.update(move |state, transaction| {
        state.uploads.marks.set_mark(first_photo, UploadMark::Sent);
        state
            .uploads
            .marks
            .set_mark(failed_photo, UploadMark::Failed);
        state.refresh_order(transaction);
    });
    app.settle();
    (folder, app)
}

#[test]
fn cameras_starts_shown_and_filters_starts_hidden_in_the_sidebar() {
    let (_folder, app) = folder_with_cameras_and_marks();

    assert!(app.state().settings.general.show_cameras_in_sidebar);
    assert!(!app.state().settings.general.show_filters_in_sidebar);
    assert!(app.shows("camera0"));
    assert!(!app.shows("saved-filter0"));
}

#[test]
fn cameras_switch_hides_and_restores_the_cameras_section_across_a_restart() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:07 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:07 10:00:01"),
    ]);
    let mut app = open(&folder);
    app.wait_until("camera counts", |state| {
        state.photos.counts().by_camera.len() == 2
    });
    assert!(app.shows("camera0"));

    open_display_tab(&mut app);
    click_in_display_settings(&mut app, "cameras-switch");
    assert!(!app.state().settings.general.show_cameras_in_sidebar);
    assert!(!app.shows("camera0"));
    app.click("close-settings");

    let mut reopened = restart(app);
    reopened.wait_until("camera counts", |state| {
        state.photos.counts().by_camera.len() == 2
    });
    assert!(!reopened.shows("camera0"));

    open_display_tab(&mut reopened);
    click_in_display_settings(&mut reopened, "cameras-switch");
    assert!(reopened.shows("camera0"));
}

#[test]
fn creating_editing_and_removing_a_saved_filter_updates_the_sidebar_and_persists() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON D5", "2026:12:07 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:07 10:00:01"),
    ]);
    let mut app = open(&folder);
    app.wait_until("camera counts", |state| {
        state.photos.counts().by_camera.len() == 2
    });
    app.click("c0");
    app.type_text("t");
    app.click("c1");
    app.type_text("t");
    let first_photo = app.state().photos.records()[0].path.clone();
    app.runtime.update(move |state, transaction| {
        state.uploads.marks.set_mark(first_photo, UploadMark::Sent);
        state.refresh_order(transaction);
    });
    app.settle();

    open_display_tab(&mut app);
    click_in_display_settings(&mut app, "filters-switch");
    click_in_display_settings(&mut app, "saved-filter-add");
    click_in_display_settings(&mut app, "saved-filter-name");
    app.type_text("To send");
    click_in_display_settings(&mut app, "saved-filter-untagged");
    click_in_display_settings(&mut app, "saved-filter-sent-segment2");
    click_in_display_settings(&mut app, "saved-filter-save");
    app.click("close-settings");

    assert_eq!(app.state().settings.saved_filters.len(), 1);
    assert_eq!(app.state().settings.saved_filters[0].name, "To send");
    assert_eq!(app.state().photos.counts().by_saved_filter, [1]);
    assert!(app.shows("saved-filter0"));

    let mut reopened = restart(app);
    reopened.wait_until("saved filter count", |state| {
        state.photos.counts().by_saved_filter == [1]
    });
    assert!(reopened.shows("saved-filter0"));

    open_display_tab(&mut reopened);
    click_in_display_settings(&mut reopened, "saved-filter-edit0");
    click_in_display_settings(&mut reopened, "saved-filter-sent-segment1");
    click_in_display_settings(&mut reopened, "saved-filter-save");
    assert_eq!(
        reopened.state().settings.saved_filters[0].sent,
        SentFilter::Sent
    );
    assert_eq!(reopened.state().photos.counts().by_saved_filter, [1]);

    click_in_display_settings(&mut reopened, "saved-filter-remove0");
    assert!(reopened.state().settings.saved_filters.is_empty());
    assert!(!reopened.shows("saved-filter0"));
}

#[test]
fn clicking_a_saved_filter_replaces_active_filters_and_clicking_again_clears() {
    let (_folder, mut app) = folder_with_cameras_and_marks();
    let mut to_send = Filter::default();
    to_send.marks.toggle_tag(TagOption::Untagged);
    to_send.sent = SentFilter::Unsent;
    let failed = Filter {
        sent: SentFilter::Failed,
        ..Filter::default()
    };
    app.runtime.update(move |state, _| {
        state.settings.general.show_filters_in_sidebar = true;
        state.settings.saved_filters = vec![
            SavedFilter::from_filter("To send".to_owned(), &to_send),
            SavedFilter::from_filter("Failed".to_owned(), &failed),
        ];
        state.refresh_counts();
    });
    app.settle();

    app.click("camera0");
    app.click("filter-star-0");
    assert_eq!(app.state().browsing.order().visible(), [0]);

    app.click("saved-filter0");
    assert_eq!(app.state().browsing.filter().camera, None);
    assert_eq!(app.state().browsing.filter().sent, SentFilter::Unsent);
    assert!(!app.state().browsing.filter().marks.stars.hides_something());
    assert!(app.shows("filter-sent"));
    assert_eq!(app.state().browsing.order().visible(), [2]);

    app.click("saved-filter1");
    assert_eq!(app.state().browsing.filter().sent, SentFilter::Failed);
    assert!(!app.state().browsing.filter().filters_marks());
    assert_eq!(app.state().browsing.order().visible(), [3]);

    app.click("saved-filter1");
    assert_eq!(app.state().browsing.filter(), &Filter::default());
    assert!(!app.shows("filter-sent"));
    assert_eq!(app.state().browsing.order().len(), 4);
}

#[test]
fn clicking_the_sent_chip_clears_only_the_sent_filter() {
    let (_folder, mut app) = folder_with_cameras_and_marks();
    let mut to_send = Filter::default();
    to_send.marks.toggle_tag(TagOption::Untagged);
    to_send.sent = SentFilter::Unsent;
    app.runtime.update(move |state, _| {
        state.settings.general.show_filters_in_sidebar = true;
        state.settings.saved_filters =
            vec![SavedFilter::from_filter("To send".to_owned(), &to_send)];
        state.refresh_counts();
    });
    app.settle();

    app.click("saved-filter0");
    assert_eq!(app.state().browsing.order().visible(), [2]);

    app.click("filter-sent");
    assert_eq!(app.state().browsing.filter().sent, SentFilter::Any);
    assert!(!app.shows("filter-sent"));
    assert_eq!(app.state().browsing.order().visible(), [0, 2]);
}

#[test]
fn saved_filter_with_search_text_opens_search_and_clears_when_toggled_off() {
    let (_folder, mut app) = folder_with_cameras_and_marks();
    let named_c = Filter {
        search_text: "c.jpg".to_owned(),
        ..Filter::default()
    };
    app.runtime.update(move |state, _| {
        state.settings.general.show_filters_in_sidebar = true;
        state.settings.saved_filters =
            vec![SavedFilter::from_filter("Photo C".to_owned(), &named_c)];
        state.refresh_counts();
    });
    app.settle();

    app.click("saved-filter0");
    assert!(app.state().browsing.search().is_open());
    assert_eq!(app.state().browsing.search().edit().text, "c.jpg");
    assert_eq!(app.state().browsing.order().visible(), [2]);

    app.click("saved-filter0");
    assert!(!app.state().browsing.search().is_open());
    assert_eq!(app.state().browsing.order().len(), 4);
}
