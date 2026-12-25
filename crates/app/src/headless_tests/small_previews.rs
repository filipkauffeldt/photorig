use std::path::Path;

use photorig_meta::Crop;
use photorig_preview::{RgbaImage, encode_jpeg};

use super::*;
use crate::send::{PairedFiles, Transmit};
use photorig_core::Action;

const SMALL: (u32, u32) = (1616, 1080);
const SMALLER: (u32, u32) = (1080, 720);
const FULL: (u32, u32) = (6000, 4000);

// A TIFF raw recording 6000 by 4000 whose only picture is a preview of the given size.
fn raw_with_preview(number: usize, (width, height): (u32, u32)) -> Vec<u8> {
    let image = RgbaImage {
        width,
        height,
        pixels: [90, 90, 90, 255].repeat((width * height) as usize),
    };
    let preview = encode_jpeg(&image, 40).unwrap();
    let entry = |tag: u16, value: u32| {
        [
            &tag.to_le_bytes()[..],
            &4u16.to_le_bytes(),
            &1u32.to_le_bytes(),
            &value.to_le_bytes(),
        ]
        .concat()
    };
    let directory = |entries: &[Vec<u8>]| {
        let count = (entries.len() as u16).to_le_bytes();
        [&count[..], &entries.concat(), &[0; 4]].concat()
    };
    let main_start = 8;
    let exif_start = main_start + 2 + 3 * 12 + 4;
    let taken = format!("2026:12:01 10:00:{number:02}\0");
    let taken_start = exif_start + 2 + 3 * 12 + 4;
    let preview_start = taken_start + taken.len() as u32;
    let main = directory(&[
        entry(0x0201, preview_start),
        entry(0x0202, preview.len() as u32),
        entry(0x8769, exif_start),
    ]);
    let date_time_original = [
        &0x9003u16.to_le_bytes()[..],
        &2u16.to_le_bytes(),
        &(taken.len() as u32).to_le_bytes(),
        &taken_start.to_le_bytes(),
    ]
    .concat();
    let exif = directory(&[
        date_time_original,
        entry(0xA002, FULL.0),
        entry(0xA003, FULL.1),
    ]);
    [
        b"II*\0\x08\0\0\0".as_slice(),
        &main,
        &exif,
        taken.as_bytes(),
        &preview,
    ]
    .concat()
}

fn folder_of(raws: &[(u32, u32)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (number, &size) in raws.iter().enumerate() {
        let name = format!("IMG_{:04}.ARW", number + 1);
        std::fs::write(folder.path().join(name), raw_with_preview(number + 1, size)).unwrap();
    }
    folder
}

fn add_jpeg(folder: &Path, name: &str) {
    let bytes = jpeg_taken_with("ILCE-9M2", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.join(name), bytes).unwrap();
}

fn select_all(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.apply(Action::SelectAll, transaction);
    });
    app.settle();
}

fn open_export_with_resize(app: &mut Harness) {
    app.runtime.update(|state, _| {
        state.open_export_dialog();
    });
    app.settle();
    app.click("export-resize-toggle");
    app.settle();
}

fn ask_for_long_edge(app: &mut Harness, long_edge: &str) {
    app.click("export-resize");
    app.command_key('a');
    app.type_text(long_edge);
    app.press(Key::Enter);
    app.settle();
}

fn shows_line(app: &mut Harness, line: &'static str) {
    app.wait_until(line, |state| {
        state.small_preview_line().as_deref() == Some(line)
    });
    assert!(app.shows_text(line), "{line}");
}

fn line_of(app: &Harness) -> Option<String> {
    app.state().small_preview_line()
}

#[test]
fn export_says_how_many_photos_will_be_the_size_of_their_raw_preview() {
    let folder = folder_of(&[SMALL, SMALL, FULL]);
    add_jpeg(folder.path(), "IMG_0009.JPG");
    let mut app = open(&folder);
    select_all(&mut app);
    app.runtime.update(|state, _| {
        state.open_export_dialog();
    });
    app.settle();
    assert_eq!(line_of(&app), None, "resize off copies the files");

    app.click("export-resize-toggle");

    shows_line(
        &mut app,
        "2 photos will be 1616 px, the size of their RAW previews",
    );
    ask_for_long_edge(&mut app, "1600");
    assert_eq!(line_of(&app), None);
    ask_for_long_edge(&mut app, "3000");
    shows_line(
        &mut app,
        "2 photos will be 1616 px, the size of their RAW previews",
    );
}

#[test]
fn one_photo_and_previews_of_several_sizes_are_worded_as_such() {
    let folder = folder_of(&[SMALL, SMALLER]);
    let mut app = open(&folder);
    open_export_with_resize(&mut app);
    shows_line(
        &mut app,
        "1 photo will be 1616 px, the size of its RAW preview",
    );

    select_all(&mut app);

    shows_line(
        &mut app,
        "2 photos will be 1080 to 1616 px, the size of their RAW previews",
    );
}

#[test]
fn upload_counts_only_the_raws_a_jpeg_is_made_from() {
    let folder = folder_of(&[SMALL, SMALL]);
    add_jpeg(folder.path(), "IMG_0001.JPG");
    let mut app = open(&folder);
    select_all(&mut app);
    app.runtime.update(|state, _| {
        state.open_upload_dialog();
    });
    app.settle();
    assert_eq!(line_of(&app), None, "originals are sent as they are");

    let choose = |app: &mut Harness, paired_files| {
        app.runtime.update(move |state, _| {
            let dialog = state.overlay.upload_dialog_mut().unwrap();
            dialog.options.transmit = Transmit::SavedAsJpeg;
            dialog.options.paired_files = paired_files;
        });
        app.settle();
    };
    choose(&mut app, PairedFiles::Both);
    shows_line(
        &mut app,
        "1 photo will be 1616 px, the size of its RAW preview",
    );

    choose(&mut app, PairedFiles::RawOnly);
    shows_line(
        &mut app,
        "2 photos will be 1616 px, the size of their RAW previews",
    );
}

#[test]
fn no_old_count_stands_while_a_new_choice_is_being_read() {
    let folder = folder_of(&[SMALL, SMALL, SMALL]);
    let mut app = open(&folder);
    let gate = app.state().photos.preview_size_gate();
    gate.hold();
    open_export_with_resize(&mut app);
    shows_line(
        &mut app,
        "1 photo will be 1616 px, the size of its RAW preview",
    );

    select_all(&mut app);
    let after_selecting = line_of(&app);
    ask_for_long_edge(&mut app, "3000");
    let after_asking_another_size = line_of(&app);
    gate.release();

    assert_eq!(after_selecting, None);
    assert_eq!(after_asking_another_size, None);
    shows_line(
        &mut app,
        "3 photos will be 1616 px, the size of their RAW previews",
    );
}

#[test]
fn no_old_count_stands_while_another_format_is_being_read() {
    let folder = folder_of(&[SMALL, SMALL, SMALL]);
    add_jpeg(folder.path(), "IMG_0001.JPG");
    let mut app = open(&folder);
    let gate = app.state().photos.preview_size_gate();
    gate.hold();
    app.runtime.update(|state, _| {
        state.open_upload_dialog();
        let dialog = state.overlay.upload_dialog_mut().unwrap();
        dialog.options.transmit = Transmit::SavedAsJpeg;
        dialog.options.paired_files = PairedFiles::RawOnly;
    });
    app.settle();
    shows_line(
        &mut app,
        "1 photo will be 1616 px, the size of its RAW preview",
    );

    select_all(&mut app);
    let for_the_raws = line_of(&app);
    app.runtime.update(|state, _| {
        let dialog = state.overlay.upload_dialog_mut().unwrap();
        dialog.options.paired_files = PairedFiles::Both;
    });
    app.settle();
    let for_both = line_of(&app);
    gate.release();

    assert_eq!((for_the_raws, for_both), (None, None));
    shows_line(
        &mut app,
        "2 photos will be 1616 px, the size of their RAW previews",
    );
}

#[test]
fn closing_the_dialog_drops_the_reading_and_nothing_is_read_twice() {
    let folder = folder_of(&[SMALL, SMALL, SMALL]);
    let mut app = open(&folder);
    let gate = app.state().photos.preview_size_gate();
    gate.hold();
    select_all(&mut app);
    app.wait_until("the info panel has read the current photo", |state| {
        let current = state.photos.records()[state.browsing.cursor()].id;
        state.photos.has_read_shooting_info_of(current)
    });
    open_export_with_resize(&mut app);
    assert!(app.state().photos.is_reading_preview_sizes());

    app.runtime.update(|state, _| state.close_overlay());
    app.settle();
    let still_reading = app.state().photos.is_reading_preview_sizes();
    gate.release();

    assert!(!still_reading);
    let all_three = "3 photos will be 1616 px, the size of their RAW previews";
    open_export_with_resize(&mut app);
    shows_line(&mut app, all_three);
    let read = app.state().photos.preview_sizes_read_from_disk();
    // The current photo's size is known from the info panel.
    assert_eq!(read, 2);
    app.runtime.update(|state, _| state.close_overlay());
    app.settle();
    open_export_with_resize(&mut app);
    shows_line(&mut app, all_three);
    assert_eq!(app.state().photos.preview_sizes_read_from_disk(), read);
}

const QUARTER: Crop = Crop {
    left: 0.0,
    top: 0.0,
    right: 0.5,
    bottom: 0.5,
    angle_degrees: 0.0,
};

fn crop_the_first_photo(app: &mut Harness) {
    app.wait_for_the_current_fields();
    app.runtime
        .update(|state, _| state.crop_photo(0, Some(QUARTER)));
    app.runtime.state.metadata.wait_for_saves();
    app.settle();
}

#[test]
fn a_cropped_raw_is_exported_from_its_preview_and_the_line_says_how_large() {
    let folder = folder_of(&[SMALL, SMALL]);
    let mut app = open(&folder);
    crop_the_first_photo(&mut app);
    select_all(&mut app);
    app.runtime.update(|state, _| {
        state.open_export_dialog();
    });
    app.settle();
    shows_line(
        &mut app,
        "1 photo will be 808 px, made from its RAW preview",
    );

    app.click("export-resize-toggle");
    shows_line(
        &mut app,
        "2 photos will be 808 to 1616 px, made from their RAW previews",
    );
    ask_for_long_edge(&mut app, "1600");
    shows_line(
        &mut app,
        "1 photo will be 808 px, made from its RAW preview",
    );
    app.click("export-resize-toggle");
    app.settle();
    let destination = tempfile::tempdir().unwrap();
    let chosen = destination.path().to_owned();
    app.runtime.update(|state, _| {
        state.set_export_folder(chosen);
        state.run_export();
    });
    app.wait_until("the export", |state| state.batch_jobs.is_idle());

    let cut = std::fs::read(destination.path().join("IMG_0001.jpg")).unwrap();
    let decoded = photorig_preview::decode_jpeg(&cut, None).unwrap();
    assert_eq!((decoded.width, decoded.height), (808, 540));
    assert!(destination.path().join("IMG_0002.ARW").is_file());
}

#[test]
fn the_longest_line_and_every_row_stay_inside_the_export_dialog() {
    let folder = folder_of(&[SMALL, SMALLER]);
    std::fs::write(folder.path().join("MOV_0001.MOV"), videos::movie_of(2)).unwrap();
    let mut app = open_listed_folder(&folder, 3);
    crop_the_first_photo(&mut app);
    select_all(&mut app);
    open_export_with_resize(&mut app);
    shows_line(
        &mut app,
        "2 photos will be 808 to 1080 px, made from their RAW previews",
    );

    let [left, top, width, height] = rect_of(&app, "export-dialog");
    let rows = [
        "export-size",
        "export-crop",
        "export-cropped",
        "export-srgb",
        "export-videos",
        "export-run",
    ];
    for key in rows {
        let [inner_left, inner_top, inner_width, inner_height] = rect_of(&app, key);
        assert!(
            inner_left >= left && inner_left + inner_width <= left + width,
            "{key}"
        );
        assert!(
            inner_top >= top && inner_top + inner_height <= top + height,
            "{key}"
        );
    }
}
