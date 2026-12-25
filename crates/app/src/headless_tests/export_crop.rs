use std::path::Path;

use photorig_meta::{Crop, CropStatement, read_photo_metadata};
use photorig_preview::{RgbaImage, decode_jpeg, encode_jpeg};

use super::*;
use photorig_core::Action;

const LEFT_HALF: Crop = Crop {
    left: 0.0,
    top: 0.0,
    right: 0.5,
    bottom: 1.0,
    angle_degrees: 0.0,
};
const ONE_CROPPED: &str = "1 cropped photo will be saved as a JPEG";

fn export_selection_to(app: &mut Harness, folder: &Path) {
    let chosen = folder.to_owned();
    app.runtime
        .update(|state, _| state.set_export_folder(chosen));
    app.settle();
    app.click("export-run");
    app.wait_until("the export", |state| state.batch_jobs.is_idle());
    app.settle();
}

fn open_export(app: &mut Harness) {
    app.runtime.update(|state, _| {
        state.open_export_dialog();
    });
    app.settle();
}

#[test]
fn export_cuts_the_crop_unless_it_is_switched_off() {
    let folder = tempfile::tempdir().unwrap();
    let picture = RgbaImage {
        width: 64,
        height: 48,
        pixels: [90, 90, 90, 255].repeat(64 * 48),
    };
    let jpeg = encode_jpeg(&picture, 90).unwrap();
    for name in ["a.jpg", "b.jpg"] {
        std::fs::write(folder.path().join(name), &jpeg).unwrap();
    }
    let png = crate::picture_file::tests::png_of((16, 16), &[90, 90, 90], None, None);
    std::fs::write(folder.path().join("c.png"), png).unwrap();
    let mut app = open_listed_folder(&folder, 3);
    app.wait_for_the_current_fields();
    for name in ["a.jpg", "c.png"] {
        let index = index_of_named_photo(&app, name);
        app.runtime
            .update(|state, _| state.crop_photo(index, Some(LEFT_HALF)));
    }
    app.runtime.state.metadata.wait_for_saves();
    app.runtime.update(|state, transaction| {
        state.apply(Action::SelectAll, transaction);
    });
    app.settle();
    let bytes_of = |folder: &Path, name: &str| std::fs::read(folder.join(name)).unwrap();

    open_export(&mut app);
    assert!(app.shows_text(ONE_CROPPED));
    rect_of(&app, "export-srgb");
    app.click("export-crop");
    app.settle();
    assert!(!app.shows_text(ONE_CROPPED));
    assert!(!app.shows_text("Convert to sRGB"));
    let untouched = tempfile::tempdir().unwrap();
    export_selection_to(&mut app, untouched.path());
    for name in ["a.jpg", "b.jpg", "c.png"] {
        assert_eq!(
            bytes_of(untouched.path(), name),
            bytes_of(folder.path(), name)
        );
    }

    open_export(&mut app);
    assert!(app.shows_text(ONE_CROPPED), "the switch is on again");
    let cut = tempfile::tempdir().unwrap();
    export_selection_to(&mut app, cut.path());
    for name in ["b.jpg", "c.png"] {
        assert_eq!(bytes_of(cut.path(), name), bytes_of(folder.path(), name));
    }
    let exported = decode_jpeg(&bytes_of(cut.path(), "a.jpg"), None).unwrap();
    assert_eq!((exported.width, exported.height), (32, 48));
    let metadata = read_photo_metadata(&cut.path().join("a.jpg")).unwrap();
    assert_eq!(
        metadata.crop,
        CropStatement::Unstated,
        "a viewer must not crop it again"
    );
}
