use photorig_core::{Action, Rating};
use photorig_meta::{CropStatement, PhotoMetadata, read_photo_metadata, write_photo_metadata};
use tempfile::TempDir;

use super::*;
use crate::crop_picture::tests::framed_pair;
use crate::facts::tests::{FRAMED_IN_THE_MIDDLE, dng_framed_in_the_middle};

fn framed_shot(orientation: u16) -> TempDir {
    let folder = photo_folder(&[]);
    let dng = folder.path().join("a.DNG");
    std::fs::write(&dng, dng_framed_in_the_middle(orientation)).unwrap();
    // why: a photo without a capture time keeps the folder's capture facts from settling
    let mut taken = PhotoMetadata::default();
    taken.fields.date_created = Some("2026-12-01T10:00:00".into());
    write_photo_metadata(&dng, &taken).unwrap();
    folder
}

fn opened(folder: &TempDir) -> Harness {
    let mut app = open(folder);
    app.wait_for_the_current_fields();
    app.wait_until("the camera's framing", |state| {
        state.photos.has_read_every_capture_fact()
    });
    app
}

fn open_the_tool(app: &mut Harness) {
    app.type_text("c");
    app.wait_until("the crop tool", |state| state.crop_tool().is_some());
}

fn apply(app: &mut Harness, action: Action) {
    app.runtime.update(|state, transaction| {
        state.apply(action, transaction);
    });
    app.settle();
}

fn saved(app: &mut Harness, folder: &TempDir) -> PhotoMetadata {
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
    read_photo_metadata(&folder.path().join("a.DNG")).unwrap()
}

fn shown(app: &Harness) -> Option<photorig_meta::Crop> {
    app.state().photos.crop_of(0)
}

#[test]
fn the_cameras_framing_is_the_starting_crop_and_only_a_change_to_it_writes_a_crop() {
    let folder = framed_shot(6);
    let mut app = opened(&folder);
    assert_eq!(shown(&app), Some(FRAMED_IN_THE_MIDDLE));

    open_the_tool(&mut app);
    assert_eq!(app.state().crop_tool().unwrap().cut_size(), [320, 360]);
    app.press(Key::Enter);
    apply(&mut app, Action::Rate3);
    apply(&mut app, Action::RotateRight);

    let written = saved(&mut app, &folder);
    assert_eq!(written.rating, Rating::new(3).unwrap());
    assert_eq!(written.crop, CropStatement::Unstated);
    let dng = std::fs::read(folder.path().join("a.DNG")).unwrap();
    assert!(!String::from_utf8_lossy(&dng).contains("HasCrop"));
    assert!(!folder.path().join("a.xmp").exists());
    assert_eq!(shown(&app), Some(FRAMED_IN_THE_MIDDLE));
}

#[test]
fn removing_the_starting_crop_lasts_until_it_is_undone() {
    let folder = framed_shot(1);
    let mut app = opened(&folder);
    apply(&mut app, Action::Rate3);
    open_the_tool(&mut app);
    app.click("crop-reset");
    app.click("crop-done");
    assert_eq!(saved(&mut app, &folder).crop, CropStatement::NoCrop);
    assert_eq!(shown(&app), None);

    apply(&mut app, Action::Undo);
    let undone = saved(&mut app, &folder);
    assert_eq!(undone.crop, CropStatement::Unstated);
    assert_eq!(undone.rating, Rating::new(3).unwrap());
    assert_eq!(shown(&app), Some(FRAMED_IN_THE_MIDDLE));

    apply(&mut app, Action::Redo);
    assert_eq!(saved(&mut app, &folder).crop, CropStatement::NoCrop);
    assert_eq!(shown(&opened(&folder)), None);
}

#[test]
fn another_programs_statement_wins_and_the_framing_returns_when_it_goes() {
    let folder = framed_shot(1);
    let mut app = opened(&folder);
    let sidecar = folder.path().join("a.xmp");
    let stating = |properties: &str| {
        format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" photoshop:DateCreated="2026-12-01T10:00:00" {properties}/></rdf:RDF></x:xmpmeta>"#
        )
    };
    let square = r#"crs:HasCrop="True" crs:CropLeft="0.25" crs:CropTop="0" crs:CropRight="0.75" crs:CropBottom="1""#;
    let cases = [
        (stating(square), Some((0.25, 0.75))),
        (stating(r#"crs:HasCrop="False""#), None),
        (stating(""), Some((0.2, 0.8))),
    ];

    for (written_elsewhere, left_and_right) in cases {
        std::fs::write(&sidecar, &written_elsewhere).unwrap();
        apply(&mut app, Action::RefreshFolder);
        app.wait_until("the refresh", |state| !state.refresh.is_running());

        let shown = shown(&app).map(|crop| (crop.left, crop.right));
        assert_eq!(shown, left_and_right, "{written_elsewhere}");
    }
}

#[test]
fn a_crop_of_a_pair_is_never_written_into_the_jpeg_the_camera_cut() {
    let folder = photo_folder(&[]);
    let [_, jpeg] = framed_pair(folder.path());
    let mut app = open_listed_folder(&folder, 1);
    app.wait_for_the_current_fields();

    open_the_tool(&mut app);
    app.click("crop-reset");
    app.click("crop-done");

    assert_eq!(saved(&mut app, &folder).crop, CropStatement::NoCrop);
    let of_the_jpeg = read_photo_metadata(&jpeg).unwrap().crop;
    assert_eq!(of_the_jpeg, CropStatement::Unstated);
}

#[test]
fn a_pasted_crop_is_stated_even_where_it_is_the_framing_already_shown() {
    let folder = framed_shot(1);
    let mut app = opened(&folder);

    apply(&mut app, Action::CopyCrop);
    app.wait_until("the copy", |state| state.cropping.clipboard.holds_a_crop());
    apply(&mut app, Action::PasteCrop);
    app.wait_until("the paste", |state| state.batch_jobs.is_idle());

    assert_eq!(
        saved(&mut app, &folder).crop,
        CropStatement::Cropped(FRAMED_IN_THE_MIDDLE)
    );
}
