use super::*;
use crate::state::Overlay;

pub(super) const DETAILS: &str = "problem-details-text";

pub(super) fn shown_details(app: &Harness) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(DETAILS))
        .and_then(|element| element.text)
}

fn sheet_with_a_broken_name_template() -> Harness {
    let destination = tempfile::tempdir().unwrap();
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.settings.ingest.destination = Some(destination.path().to_owned());
        state.settings.ingest.rename = true;
        state.settings.ingest.file_name_template =
            "{date}_{a_variable_nobody_ever_defined}_{filename}".into();
    });
    app.command_key('g');
    app
}

#[test]
fn a_broken_name_template_reads_short_and_keeps_the_whole_message_behind_the_icon() {
    let mut app = sheet_with_a_broken_name_template();

    assert!(app.shows_text("Invalid template"));
    assert_eq!(shown_details(&app), None);
    app.click("ingest-problem-details");

    let details = shown_details(&app).expect("the details are open");
    assert!(
        details.contains("a_variable_nobody_ever_defined"),
        "{details}"
    );
}

#[test]
fn open_details_wrap_can_be_selected_and_keep_the_app_shortcuts_out() {
    let mut app = sheet_with_a_broken_name_template();
    app.click("ingest-problem-details");
    let details = shown_details(&app).unwrap();
    let [_, _, width, height] = rect_of(&app, DETAILS);
    assert!(width < crate::theme::size::PROBLEM_DETAILS);
    assert!(height > 1.5 * crate::theme::type_::BODY.size, "{height}");

    app.click(DETAILS);
    app.command_key('a');
    assert_eq!(app.runtime.selected_text(), Some(details));
    app.command_key('g');

    assert!(shown_details(&app).is_some());
    assert!(matches!(app.state().overlay.top, Overlay::Ingest));
}

#[test]
fn escape_or_a_press_outside_closes_only_the_details() {
    let mut app = sheet_with_a_broken_name_template();
    app.click("ingest-problem-details");

    app.press(rune::Key::Escape);

    assert_eq!(shown_details(&app), None);
    assert!(matches!(app.state().overlay.top, Overlay::Ingest));
    app.click("ingest-problem-details");
    app.click_at((4.0, 4.0));
    assert_eq!(shown_details(&app), None);
    assert!(matches!(app.state().overlay.top, Overlay::Ingest));
}

#[test]
fn a_reported_problem_keeps_its_cause_behind_the_toast_icon_for_as_long_as_it_is_read() {
    let mut app = synthetic(5);
    app.runtime.update(|state, transaction| {
        let cause = std::io::Error::other("the disk that holds the settings was unplugged");
        state.notices.report_problem("Settings not saved", &cause);
        transaction.instant();
    });
    app.settle();

    app.click("toast-details");
    for _ in 0..8 {
        app.runtime.frame(1.0);
    }

    assert!(app.shows_text("Settings not saved"));
    assert_eq!(
        shown_details(&app).as_deref(),
        Some("the disk that holds the settings was unplugged")
    );
    app.press(rune::Key::Escape);
    for _ in 0..8 {
        app.runtime.frame(1.0);
    }
    assert!(!app.shows("toast"));
}

fn report_an_unsaved_setting(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        let cause = std::io::Error::other("the disk that holds the settings was unplugged");
        state.notices.report_problem("Settings not saved", &cause);
        transaction.instant();
    });
    app.settle();
}

#[test]
fn a_notice_raised_over_the_copy_fields_popover_still_opens_its_details() {
    let mut app = synthetic(5);
    app.click("copy-fields");
    report_an_unsaved_setting(&mut app);

    app.click("toast-details");

    assert!(shown_details(&app).is_some());
    assert!(matches!(app.state().overlay.top, Overlay::CopyFields));
    app.press(rune::Key::Escape);
    assert_eq!(shown_details(&app), None);
    assert!(app.shows("copy-fields-popover"));
}

#[test]
fn a_notice_beside_the_copy_fields_popover_covers_neither_it_nor_the_buttons_under_it() {
    let mut app = synthetic(5);
    app.click("copy-fields");

    report_an_unsaved_setting(&mut app);

    let notice = rect_of(&app, "toast");
    for key in ["copy-fields-popover", "copy-metadata", "copy-fields"] {
        assert!(!overlap(notice, rect_of(&app, key)), "{key}: {notice:?}");
    }
    assert!(notice[0] >= 0.0 && notice[1] >= 0.0);
    assert!(notice[0] + notice[2] <= SIZE.0 && notice[1] + notice[3] <= SIZE.1);
}

fn overlap([left, top, width, height]: [f32; 4], other: [f32; 4]) -> bool {
    let [other_left, other_top, other_width, other_height] = other;
    left < other_left + other_width
        && other_left < left + width
        && top < other_top + other_height
        && other_top < top + height
}
