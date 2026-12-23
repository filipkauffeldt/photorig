use photorig_core::{ColorLabel, Rating};
use rune::{A11yAuditOptions, A11yAuditRule, Color};

use super::*;
use crate::state::{UploadMark, ViewMode};

const TEXT_CONTRAST_FLOOR: f32 = 4.5;

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let first = first.luminance();
    let second = second.luminance();
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[test]
fn every_text_token_reaches_4_5_to_1_on_the_surfaces_it_is_drawn_on() {
    let colors = crate::theme::colors();
    let surfaces = [
        ("base", colors.base),
        ("sheet", colors.sheet),
        ("raised", colors.raised),
        ("hover", colors.hover),
    ];
    for (surface_name, surface) in surfaces {
        for (token_name, ink) in [
            ("text", colors.text),
            ("muted", colors.muted),
            ("dim", colors.dim),
        ] {
            let ratio = contrast_ratio(ink, surface);
            assert!(
                ratio >= TEXT_CONTRAST_FLOOR,
                "{token_name} on {surface_name} is {ratio:.2}:1"
            );
        }
        assert!(
            contrast_ratio(colors.dim, surface) < contrast_ratio(colors.muted, surface),
            "dim must stay weaker than muted on {surface_name}"
        );
    }
    let highlight_ratio = contrast_ratio(colors.text, colors.found);
    assert!(
        highlight_ratio >= TEXT_CONTRAST_FLOOR,
        "text on found is {highlight_ratio:.2}:1"
    );
}

fn accessible_name_of(app: &Harness, key: &str) -> Option<String> {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.accessible_name)
}

fn selected_state_of(app: &Harness, key: &str) -> Option<bool> {
    let tree = app.runtime.accessibility_tree();
    tree.nodes
        .iter()
        .find(|(_, node)| node.author_id() == Some(key))
        .and_then(|(_, node)| node.is_selected())
}

fn mark_a_photo_for_screen_readers(app: &mut Harness, index: usize) {
    let path = app.state().photos.records()[index].path.clone();
    app.runtime.update(|state, _| {
        state
            .photos
            .stage_marks(index, Rating::new(4).unwrap(), Some(ColorLabel::Red), true);
        state.uploads.marks.set_mark(path, UploadMark::Sent);
    });
    app.settle();
}

#[test]
fn a_photo_whose_upload_waits_is_named_as_waiting_to_upload() {
    let mut app = synthetic(10);
    let unmarked_name = accessible_name_of(&app, "c0").expect("a named tile");
    let path = app.state().photos.records()[0].path.clone();
    app.runtime
        .update(|state, _| state.uploads.marks.set_mark(path, UploadMark::Waiting));
    app.settle();
    let expected = format!("{unmarked_name}, waiting to upload");

    assert_eq!(
        accessible_name_of(&app, "c0").as_deref(),
        Some(expected.as_str())
    );
}

#[test]
fn a_marked_photo_is_named_by_its_file_and_marks_in_the_grid_and_filmstrip() {
    let mut app = synthetic(10);
    mark_a_photo_for_screen_readers(&mut app, 0);
    let name = app.state().photos.image_name(0);
    let expected = format!("{name}, 4 stars, red, tagged, uploaded");

    assert_eq!(
        accessible_name_of(&app, "c0").as_deref(),
        Some(expected.as_str())
    );
    app.type_text("e");
    app.settle();
    assert_eq!(
        accessible_name_of(&app, "s0").as_deref(),
        Some(expected.as_str())
    );
    app.type_text("g");
    app.settle();
    app.runtime.update(|state, _| state.photos.stage_copying(1));
    app.settle();
    let copying_name = app.state().photos.image_name(1);
    let expected_copying = format!("{copying_name}, copying");
    assert_eq!(
        accessible_name_of(&app, "c1").as_deref(),
        Some(expected_copying.as_str())
    );

    let folder = photo_folder(&[("good.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    std::fs::write(folder.path().join("broken.jpg"), b"not a photo").unwrap();
    let mut app = open_listed_folder(&folder, 2);
    let broken = index_of_named_photo(&app, "broken.jpg");
    app.wait_until("the unreadable photo", |state| {
        state.loader.is_unreadable(broken)
    });
    app.settle();
    mark_a_photo_for_screen_readers(&mut app, broken);
    let expected_unreadable = "broken.jpg, Unreadable, 4 stars, red, tagged, uploaded".to_owned();

    assert_eq!(
        accessible_name_of(&app, &format!("c{broken}")).as_deref(),
        Some(expected_unreadable.as_str())
    );
    app.click(&format!("c{broken}"));
    app.type_text("e");
    app.settle();
    assert_eq!(
        accessible_name_of(&app, &format!("s{broken}")).as_deref(),
        Some(expected_unreadable.as_str())
    );
    assert_eq!(
        accessible_name_of(&app, "stage").as_deref(),
        Some(expected_unreadable.as_str())
    );
}

#[test]
fn photo_tiles_expose_whether_they_are_selected() {
    let mut app = synthetic(10);

    assert_eq!(selected_state_of(&app, "c0"), Some(true));
    assert_eq!(selected_state_of(&app, "c1"), Some(false));
    app.click("c1");
    assert_eq!(selected_state_of(&app, "c0"), Some(false));
    assert_eq!(selected_state_of(&app, "c1"), Some(true));
    app.type_text("e");
    app.settle();
    assert_eq!(selected_state_of(&app, "s0"), Some(false));
    assert_eq!(selected_state_of(&app, "s1"), Some(true));
}

fn unnamed_controls(app: &Harness) -> Vec<String> {
    let options = A11yAuditOptions::new()
        .disable(A11yAuditRule::FocusRoleMismatch)
        .disable(A11yAuditRule::SmallTarget)
        .disable(A11yAuditRule::UnnamedImage)
        .disable(A11yAuditRule::LabelInNameMismatch)
        .disable(A11yAuditRule::DuplicateSiblingName);
    app.runtime
        .a11y_audit_with(&options)
        .into_iter()
        .filter(|issue| issue.rule == A11yAuditRule::UnnamedControl)
        .map(|issue| format!("{:?} {}: {}", issue.key, issue.role, issue.detail))
        .collect()
}

fn assert_every_control_is_named(app: &Harness, view: &str) {
    let issues = unnamed_controls(app);
    assert!(issues.is_empty(), "{view}: {issues:?}");
}

#[test]
fn every_pressable_element_in_the_main_views_has_a_name() {
    let mut app = synthetic(20);
    assert_every_control_is_named(&app, "grid");
    app.type_text("e");
    app.settle();
    assert_every_control_is_named(&app, "single view");
    app.type_text("g");
    app.settle();
    assert_eq!(
        app.state().browsing.view_mode(),
        ViewMode::Grid,
        "returned to the grid"
    );
    app.type_text("v");
    app.settle();
    assert_every_control_is_named(&app, "compare view");
}
