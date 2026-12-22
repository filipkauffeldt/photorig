use super::zoom::grey_jpeg;
use super::*;
use crate::shooting_info::tests::raw_with_recorded_size_and_previews;

fn wait_for_shooting_info_of_cursor(app: &mut Harness) {
    app.wait_until("the cursor's shooting info", |state| {
        state
            .photos
            .record(state.browsing.cursor())
            .is_some_and(|record| state.photos.has_read_shooting_info_of(record.id))
    });
}

#[test]
fn the_zoom_label_says_preview_for_a_low_resolution_photo_in_single_and_compare_view() {
    let folder = tempfile::tempdir().unwrap();
    let preview = grey_jpeg(192, 128);
    std::fs::write(
        folder.path().join("a-low.NEF"),
        raw_with_recorded_size_and_previews(1, (600, 400), &[&preview]),
    )
    .unwrap();
    std::fs::write(
        folder.path().join("b-native.jpg"),
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:01", 1),
    )
    .unwrap();
    let mut app = open_listed_folder(&folder, 2);
    let low = index_of_named_photo(&app, "a-low.NEF");
    let native = index_of_named_photo(&app, "b-native.jpg");
    app.click(&format!("c{low}"));
    wait_for_shooting_info_of_cursor(&mut app);
    app.type_text("e");
    app.wait_for_the_shown_picture();
    app.type_text("z");
    app.wait_for_the_shown_picture();

    assert_eq!(app.state().browsing.zoomed_level(), Some(1.0));
    assert!(app.shows_text("Preview 100 %"));
    assert!(!app.shows_text("100 %"));
    app.type_text("+");
    app.settle();
    assert_eq!(app.state().browsing.zoomed_level(), Some(2.0));
    assert!(app.shows_text("Preview 200 %"));

    app.type_text("g");
    app.click(&format!("c{native}"));
    app.click_holding(&format!("c{low}"), command());
    app.type_text("v");
    app.settle();
    app.type_text("z");
    app.settle();
    wait_for_shooting_info_of_cursor(&mut app);
    app.settle();
    assert_eq!(app.state().browsing.cursor(), low);
    assert!(app.shows_text("Preview 100 %"));

    app.press(Key::Left);
    wait_for_shooting_info_of_cursor(&mut app);
    app.settle();
    assert_eq!(app.state().browsing.cursor(), native);
    assert!(app.shows_text("100 %"));
    assert!(!app.shows_text("Preview 100 %"));
}
