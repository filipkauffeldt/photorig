use super::*;
use rune::OpenPathError;

const TWO_PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
];

#[test]
fn command_o_asks_for_a_folder_and_opens_it() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = synthetic(50);

    app.command_key('o');
    app.answer_folder_dialog(Some(folder.path()), false);

    assert_eq!(app.state().photos.image_count(), 2);
    assert!(!app.shows_text("NIKON D5"));
    let saved = app.saved_state().folder_history;
    assert_eq!(saved.recent_folders, [canonical_of(&folder)]);
}

#[test]
fn a_recent_folder_opens_on_a_click() {
    let first = photo_folder(TWO_PHOTOS);
    let second = photo_folder(&TWO_PHOTOS[..1]);
    let mut app = open(&first);
    app.click("open-folder");
    app.answer_folder_dialog(Some(second.path()), false);
    assert_eq!(app.state().photos.image_count(), 1);

    app.click("folder1");

    assert_eq!(app.state().photos.image_count(), 2);
    assert_eq!(
        app.state().folder.path,
        Some(crate::state::canonical(first.path()))
    );
}

#[test]
fn command_e_hands_the_selected_files_to_the_system_opener() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = open(&folder);
    app.command_key('a');

    app.command_key('e');

    let opened: Vec<_> = app
        .runtime
        .take_path_requests()
        .into_iter()
        .filter_map(|request| Some(request.path.file_name()?.to_owned()))
        .collect();
    assert_eq!(opened, ["a.jpg", "b.jpg"]);
}

fn use_editor(app: &mut Harness, command: &str, arguments: &str) {
    app.runtime.update(|state, _| {
        state.settings.editor.command = command.into();
        state.settings.editor.arguments = arguments.into();
    });
}

#[test]
fn command_e_launches_the_configured_editor_with_the_files_between_its_arguments() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = open(&folder);
    use_editor(&mut app, "darktable", "--style 'News desk' {files} --end");
    app.command_key('a');

    app.command_key('e');

    let requests = app.runtime.take_open_with_requests();
    assert_eq!(requests.len(), 1);
    let launched = &requests[0];
    assert_eq!(launched.application, PathBuf::from("darktable"));
    assert_eq!(
        launched
            .paths
            .iter()
            .filter_map(|path| path.file_name()?.to_str())
            .collect::<Vec<_>>(),
        ["a.jpg", "b.jpg"]
    );
    assert_eq!(launched.args_before, ["--style", "News desk"]);
    assert_eq!(launched.args_after, ["--end"]);
    assert!(app.runtime.take_path_requests().is_empty());
}

#[test]
fn an_editor_that_cannot_start_is_reported() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = open(&folder);
    use_editor(&mut app, "/no/such/editor", "{files}");
    app.runtime
        .set_headless_open_with_error(Some(OpenPathError::Failed("not found".into())));

    app.command_key('e');

    assert!(app.shows("toast"));
    assert_eq!(
        app.state()
            .notices
            .toast()
            .as_ref()
            .map(|toast| toast.message.as_str()),
        Some("Cannot start editor")
    );
}

#[test]
fn a_folder_opens_with_only_its_own_photos_and_the_sidebar_lists_no_subfolders() {
    let shoot = tempfile::tempdir().unwrap();
    for (name, second) in [
        ("top.jpg", "00"),
        ("2026-12-01/a.jpg", "01"),
        ("2026-12-02/b.jpg", "02"),
        ("Export/e.jpg", "04"),
    ] {
        let path = shoot.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let taken = format!("2026:12:01 10:00:{second}");
        std::fs::write(path, jpeg_taken_with("NIKON Z 6", &taken, 1)).unwrap();
    }
    let elsewhere = photo_folder(TWO_PHOTOS);
    let mut app = open(&elsewhere);

    app.runtime.update(|state, transaction| {
        state.open_folder(shoot.path(), transaction);
    });
    app.settle();

    assert_eq!(app.visible_names(), ["top.jpg"]);
    assert_eq!(app.recent_folder_names().len(), 2);
    assert!(app.shows("folder0") && app.shows("folder1"));
    assert!(!app.shows("folder2"));
    assert!(!app.shows_text("Export"));
    assert!(!app.shows_text("2026-12-01"));
}

#[test]
fn opening_the_same_folder_by_another_spelling_lists_it_once() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = open(&folder);
    let spelled_with_a_trailing_separator = PathBuf::from(format!(
        "{}{}",
        folder.path().display(),
        std::path::MAIN_SEPARATOR
    ));

    app.runtime.update(|state, transaction| {
        state.open_folder(&spelled_with_a_trailing_separator, transaction);
    });
    app.settle();

    assert_eq!(app.recent_folder_names().len(), 1);
}

fn three_recent_folders() -> (Vec<TempDir>, Harness) {
    let folders: Vec<TempDir> = (0..3).map(|_| photo_folder(TWO_PHOTOS)).collect();
    let mut app = open(&folders[0]);
    for folder in &folders[1..] {
        app.runtime.update(|state, transaction| {
            state.open_folder(folder.path(), transaction);
        });
        app.settle();
    }
    (folders, app)
}

fn open_folder_path(app: &Harness) -> Option<PathBuf> {
    app.state().folder.path.clone()
}

fn canonical_of(folder: &TempDir) -> PathBuf {
    crate::state::canonical(folder.path())
}

fn recent_folder_paths(app: &Harness) -> Vec<PathBuf> {
    app.state()
        .folder_list
        .rows()
        .iter()
        .map(|row| row.path.clone())
        .collect()
}

impl Harness {
    fn recent_folder_names(&self) -> Vec<String> {
        self.state()
            .folder_list
            .rows()
            .iter()
            .map(|row| row.name.clone())
            .collect()
    }

    pub(super) fn opacity_of(&self, key: &str) -> f32 {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"))
            .opacity
    }
}

#[test]
fn the_close_button_is_always_shown_on_the_open_folder_and_on_hover_for_the_others() {
    let (_folders, mut app) = three_recent_folders();
    let (x, y) = app.position("folder1");
    app.runtime.pointer_move(0.0, 0.0);
    app.settle();

    assert_eq!(app.opacity_of("close-folder0"), 1.0);
    assert_eq!(app.opacity_of("close-folder1"), 0.0);

    app.runtime.pointer_move(x, y);
    app.settle();

    assert_eq!(app.opacity_of("close-folder1"), 1.0);
}

#[test]
fn closing_a_folder_that_is_not_open_leaves_the_open_one_alone() {
    let (folders, mut app) = three_recent_folders();

    app.click("close-folder1");

    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[2])));
    assert_eq!(
        recent_folder_paths(&app),
        [canonical_of(&folders[2]), canonical_of(&folders[0])]
    );
    assert!(folders[1].path().join("a.jpg").exists());
}

#[test]
fn a_middle_click_closes_a_folder_without_opening_it() {
    let (folders, mut app) = three_recent_folders();

    app.middle_click("folder2");

    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[2])));
    assert_eq!(
        recent_folder_paths(&app),
        [canonical_of(&folders[2]), canonical_of(&folders[1])]
    );
    let saved = app.saved_state().folder_history;
    assert!(!saved.recent_folders.contains(&canonical_of(&folders[0])));
}

#[test]
fn closing_folders_goes_back_through_them_in_the_order_they_were_opened() {
    let (folders, mut app) = three_recent_folders();
    for folder in [&folders[0], &folders[2], &folders[1]] {
        app.runtime.update(|state, transaction| {
            state.open_folder(folder.path(), transaction);
        });
    }
    app.settle();

    app.command_key('w');
    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[2])));
    assert_eq!(app.state().photos.image_count(), 2);
    app.command_key('w');

    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[0])));
}

#[test]
fn mod_w_closes_the_open_folder_and_opens_the_next() {
    let (folders, mut app) = three_recent_folders();

    app.command_key('w');

    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[1])));
    assert_eq!(
        recent_folder_paths(&app),
        [canonical_of(&folders[1]), canonical_of(&folders[0])]
    );
    assert!(folders[2].path().join("a.jpg").exists());
}

#[test]
fn closing_every_folder_shows_an_empty_library_with_an_open_folder_button() {
    let (folders, mut app) = three_recent_folders();

    for _ in 0..3 {
        app.command_key('w');
    }

    assert!(app.state().library_is_empty());
    assert_eq!(app.state().photos.image_count(), 0);
    assert!(app.state().folder_list.rows().is_empty());
    assert!(app.shows("open-folder-empty"));
    assert!(!app.shows_text("No images"));
    assert!(app.saved_state().folder_history.recent_folders.is_empty());
    assert!(
        folders
            .iter()
            .all(|folder| folder.path().join("a.jpg").exists())
    );

    app.command_key('w');
    assert!(app.state().library_is_empty());
}

#[test]
fn the_open_folder_button_of_the_empty_library_asks_for_a_folder_and_opens_it() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = open(&folder);
    app.command_key('w');

    app.click("open-folder-empty");
    app.answer_folder_dialog(Some(folder.path()), false);

    assert_eq!(app.state().photos.image_count(), 2);
    assert!(!app.shows("open-folder-empty"));
    assert_eq!(app.recent_folder_names().len(), 1);
}

#[test]
fn closing_the_sample_library_opens_the_most_recent_folder() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state
            .folder_list
            .history
            .remember_folder(folder.path().to_owned());
        state.refresh_recent_folders();
    });

    app.command_key('w');

    assert_eq!(open_folder_path(&app), Some(canonical_of(&folder)));
}

fn raw_with_jpeg_folder(jpeg_name: &str) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let raw = crate::facts::tests::exif_tiff("NIKON D5", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.path().join("ND5_0829.NEF"), raw).unwrap();
    let jpeg = jpeg_taken_with("NIKON D5", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.path().join(jpeg_name), jpeg).unwrap();
    folder
}

#[test]
fn a_raw_and_its_jpeg_open_as_one_cell_whatever_the_case_of_the_extension() {
    for jpeg_name in ["ND5_0829.jpg", "ND5_0829.JPG", "ND5_0829.jpeg"] {
        let folder = raw_with_jpeg_folder(jpeg_name);

        let app = open(&folder);

        assert_eq!(app.visible_names(), ["ND5_0829.NEF"], "{jpeg_name}");
        assert_eq!(
            app.state().photos.records()[0].companion,
            Some(canonical_of(&folder).join(jpeg_name)),
            "{jpeg_name}"
        );
    }
}

fn raf_holding(jpeg: &[u8]) -> Vec<u8> {
    // The RAF header: magic, then the big-endian offset and length of the camera's JPEG.
    const HEADER_BYTES: usize = 148;
    const JPEG_RANGE_POSITION: usize = 84;
    let mut raf = vec![0; HEADER_BYTES];
    raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
    let range = [HEADER_BYTES as u32, jpeg.len() as u32].map(u32::to_be_bytes);
    raf[JPEG_RANGE_POSITION..JPEG_RANGE_POSITION + 8].copy_from_slice(range.as_flattened());
    raf.extend_from_slice(jpeg);
    raf
}

#[test]
fn a_raf_and_its_jpeg_open_as_one_cell_read_from_the_raf() {
    let folder = tempfile::tempdir().unwrap();
    let embedded = jpeg_taken_with("X-T5", "2026:12:01 10:00:00", 1);
    std::fs::write(folder.path().join("DSCF0001.RAF"), raf_holding(&embedded)).unwrap();
    std::fs::write(folder.path().join("DSCF0001.JPG"), &embedded).unwrap();

    let mut app = open(&folder);

    assert_eq!(app.visible_names(), ["DSCF0001.RAF"]);
    assert_eq!(
        app.state().photos.records()[0].companion,
        Some(canonical_of(&folder).join("DSCF0001.JPG"))
    );
    app.wait_until("the camera read from the RAF", |state| {
        state.photos.records()[0].camera.model.as_deref() == Some("X-T5")
    });
}

#[test]
fn marks_on_a_pair_go_to_its_one_cell_and_come_back_on_reopening() {
    let folder = raw_with_jpeg_folder("ND5_0829.jpg");
    let mut app = open(&folder);

    app.type_text("3");
    app.runtime.update(|state, _| state.save_before_closing());

    let sidecar = std::fs::read_to_string(folder.path().join("ND5_0829.xmp")).unwrap();
    assert!(sidecar.contains("<xmp:Rating>3</xmp:Rating>"), "{sidecar}");
    assert!(!folder.path().join("ND5_0829.jpg.xmp").exists());
    let mut reopened = open(&folder);
    reopened.wait_until("the saved rating", |state| {
        state.photos.records()[0].rating == photorig_core::Rating::new(3).unwrap()
    });
    assert_eq!(reopened.visible_names(), ["ND5_0829.NEF"]);
}

fn folder_of_raws_rated_in_camera(photos: &[(&str, u8)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (second, (name, stars)) in photos.iter().enumerate() {
        let taken = format!("2026:12:01 10:00:{second:02}");
        let raw = crate::facts::tests::nef_rated_in_camera("NIKON Z 6", &taken, *stars);
        std::fs::write(folder.path().join(name), raw).unwrap();
    }
    folder
}

fn rating_shown_for(app: &Harness, name: &str) -> photorig_core::Rating {
    let index = (0..app.state().photos.image_count())
        .find(|&index| app.state().photos.image_name(index) == name)
        .unwrap_or_else(|| panic!("no photo {name}"));
    app.state().photos.records()[index].rating
}

fn wait_for_rating_shown_for(app: &mut Harness, name: &str, stars: u8) {
    app.wait_until("the rating to show", |state| {
        (0..state.photos.image_count()).any(|index| {
            state.photos.image_name(index) == name
                && state.photos.records()[index].rating
                    == photorig_core::Rating::new(stars).unwrap()
        })
    });
}

fn rating_on_disk(folder: &TempDir, name: &str) -> photorig_core::Rating {
    let path = folder.path().join(name);
    crate::metadata::scan_sidecar(
        photorig_core::ImageId(0),
        &path,
        &crate::metadata::UnsavedChanges::default(),
    )
    .map_or(photorig_core::Rating::default(), |scanned| {
        scanned.marks.rating
    })
}

fn sidecars_in(folder: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".xmp"))
        .collect();
    names.sort();
    names
}

#[test]
fn a_raw_without_a_sidecar_shows_the_rating_set_in_the_camera_and_writes_nothing() {
    let folder = folder_of_raws_rated_in_camera(&[("a.NEF", 3), ("b.NEF", 0), ("c.NEF", 5)]);

    let mut app = open(&folder);
    wait_for_rating_shown_for(&mut app, "a.NEF", 3);
    wait_for_rating_shown_for(&mut app, "c.NEF", 5);
    app.runtime.update(|state, _| state.save_before_closing());

    assert_eq!(
        rating_shown_for(&app, "b.NEF"),
        photorig_core::Rating::default()
    );
    assert_eq!(sidecars_in(&folder), Vec::<String>::new());
}

#[test]
fn a_rating_in_the_sidecar_beats_the_one_set_in_the_camera_when_a_folder_opens() {
    let folder = folder_of_raws_rated_in_camera(&[("a.NEF", 3), ("b.NEF", 3)]);
    std::fs::write(
        folder.path().join("a.xmp"),
        photorig_meta::packet_for(&photorig_meta::PhotoMetadata {
            rating: photorig_core::Rating::new(2).unwrap(),
            ..photorig_meta::PhotoMetadata::default()
        }),
    )
    .unwrap();

    let mut app = open(&folder);
    wait_for_rating_shown_for(&mut app, "a.NEF", 2);
    wait_for_rating_shown_for(&mut app, "b.NEF", 3);
}

#[test]
fn changing_the_rating_of_a_camera_rated_raw_writes_the_sidecar_and_zero_clears_it() {
    let folder = folder_of_raws_rated_in_camera(&[("a.NEF", 3)]);
    let mut app = open(&folder);
    wait_for_rating_shown_for(&mut app, "a.NEF", 3);

    app.type_text("4");
    app.runtime.update(|state, _| state.save_before_closing());
    let sidecar = std::fs::read_to_string(folder.path().join("a.xmp")).unwrap();
    assert!(sidecar.contains("<xmp:Rating>4</xmp:Rating>"), "{sidecar}");

    app.type_text("0");
    app.runtime.update(|state, _| state.save_before_closing());
    assert_eq!(
        rating_on_disk(&folder, "a.NEF"),
        photorig_core::Rating::default()
    );
}

#[test]
fn clearing_the_camera_rating_of_a_raw_that_has_no_sidecar_yet_is_kept() {
    let folder = folder_of_raws_rated_in_camera(&[("a.NEF", 3)]);
    let mut app = open(&folder);
    wait_for_rating_shown_for(&mut app, "a.NEF", 3);

    app.type_text("0");
    app.runtime.update(|state, _| state.save_before_closing());

    assert_eq!(sidecars_in(&folder), ["a.xmp"]);
    assert_eq!(
        rating_on_disk(&folder, "a.NEF"),
        photorig_core::Rating::default()
    );
}
