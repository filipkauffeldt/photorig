use std::path::Path;

use cull_core::Rating;

use super::*;
use crate::facts::tests::exif_tiff;
use crate::state::canonical;

fn write_raw(folder: &Path, name: &str, model: &str, capture_time: &str) {
    std::fs::write(folder.join(name), exif_tiff(model, capture_time, 1)).unwrap();
}

fn sony_pair_folder() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    write_raw(
        folder.path(),
        "DSC00001.ARW",
        "ILCE-7M4",
        "2026:12:01 10:00:00",
    );
    let jpeg = jpeg_taken_with("ILCE-7M4", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.path().join("DSC00001.JPG"), jpeg).unwrap();
    folder
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn rate_and_save(app: &mut Harness, stars: &str) {
    app.type_text(stars);
    app.runtime.update(|state, _| state.save_before_closing());
}

#[test]
fn a_folder_lists_sony_and_canon_raws_with_their_cameras() {
    let folder = tempfile::tempdir().unwrap();
    write_raw(
        folder.path(),
        "DSC00001.ARW",
        "ILCE-7M4",
        "2026:12:01 10:00:00",
    );
    write_raw(
        folder.path(),
        "IMG_0002.CR2",
        "Canon EOS 5D Mark III",
        "2026:12:01 10:00:05",
    );
    std::fs::write(folder.path().join("notes.txt"), "not a photo").unwrap();

    let app = open(&folder);

    assert_eq!(app.visible_names(), ["DSC00001.ARW", "IMG_0002.CR2"]);
    let cameras: Vec<Option<&str>> = (app.state().records.iter())
        .map(|record| record.camera.model.as_deref())
        .collect();
    assert_eq!(cameras, [Some("ILCE-7M4"), Some("Canon EOS 5D Mark III")]);
}

#[test]
fn an_arw_and_its_jpeg_open_as_one_photo() {
    let folder = sony_pair_folder();

    let app = open(&folder);

    assert_eq!(app.visible_names(), ["DSC00001.ARW"]);
    assert_eq!(
        app.state().records[0].companion,
        Some(folder.path().join("DSC00001.JPG"))
    );
}

#[test]
fn rating_an_arw_writes_a_sidecar_and_leaves_the_raw_untouched() {
    let folder = sony_pair_folder();
    let raw_before = std::fs::read(folder.path().join("DSC00001.ARW")).unwrap();
    let mut app = open(&folder);

    rate_and_save(&mut app, "4");

    let sidecar = std::fs::read_to_string(folder.path().join("DSC00001.xmp")).unwrap();
    assert!(sidecar.contains("<xmp:Rating>4</xmp:Rating>"), "{sidecar}");
    let raw_after = std::fs::read(folder.path().join("DSC00001.ARW")).unwrap();
    assert_eq!(raw_after, raw_before);
    let reopened = restart(app);
    assert_eq!(reopened.state().records[0].rating, Rating(4));
}

#[test]
fn moving_an_arw_pair_moves_the_jpeg_and_the_sidecar_with_it() {
    let folder = sony_pair_folder();
    let destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    rate_and_save(&mut app, "2");

    app.runtime.update(|state, transaction| {
        state.select(0);
        state.move_selection_to(&canonical(destination.path()), transaction);
    });
    app.settle();

    assert_eq!(names_in(folder.path()), Vec::<String>::new());
    assert_eq!(
        names_in(destination.path()),
        ["DSC00001.ARW", "DSC00001.JPG", "DSC00001.xmp"]
    );
}
