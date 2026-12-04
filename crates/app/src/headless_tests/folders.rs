use super::*;

const TWO_PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
];

#[test]
fn command_o_asks_for_a_folder_and_opens_it() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = synthetic(50);

    app.command_key('o');
    app.runtime
        .resolve_file_dialog(Some(folder.path().to_owned()))
        .unwrap();
    app.settle();

    assert_eq!(app.state().image_count(), 2);
    assert!(!app.shows_text("NIKON D5"));
    assert!(app.saved_settings().contains("recent_folders"));
}

#[test]
fn a_recent_folder_opens_on_a_click() {
    let first = photo_folder(TWO_PHOTOS);
    let second = photo_folder(&TWO_PHOTOS[..1]);
    let mut app = open(&first);
    app.click("open-folder");
    app.runtime
        .resolve_file_dialog(Some(second.path().to_owned()))
        .unwrap();
    app.settle();
    assert_eq!(app.state().image_count(), 1);

    app.click("folder1");

    assert_eq!(app.state().image_count(), 2);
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

#[test]
fn an_editor_that_cannot_start_is_reported() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.settings.editor.command = "/no/such/editor".into();
    });

    app.command_key('e');

    assert!(app.shows("toast"));
    assert_eq!(
        app.state()
            .toast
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
    }
    app.settle();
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
        .recent_folders
        .iter()
        .map(|row| row.path.clone())
        .collect()
}

impl Harness {
    fn recent_folder_names(&self) -> Vec<String> {
        self.state()
            .recent_folders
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

    fn middle_click(&mut self, key: &str) {
        let (x, y) = self.position(key);
        self.runtime.pointer_move(x, y);
        self.runtime.button_down(x, y, rune::PointerButton::Middle);
        self.runtime.button_up(x, y, rune::PointerButton::Middle);
        self.settle();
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
    assert!(
        !app.saved_settings()
            .contains(folders[0].path().to_str().unwrap())
    );
}

#[test]
fn closing_the_open_folder_opens_the_next_one_in_the_list() {
    let (folders, mut app) = three_recent_folders();
    app.click("folder1");
    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[1])));

    app.click("close-folder1");

    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[0])));
    assert_eq!(app.state().image_count(), 2);
}

#[test]
fn closing_the_last_folder_in_the_list_opens_the_one_before_it() {
    let (folders, mut app) = three_recent_folders();
    app.click("folder2");

    app.click("close-folder2");

    assert_eq!(open_folder_path(&app), Some(canonical_of(&folders[1])));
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
    assert_eq!(app.state().image_count(), 0);
    assert!(app.state().recent_folders.is_empty());
    assert!(app.shows("open-folder-empty"));
    assert!(!app.shows_text("No images"));
    assert!(app.saved_settings().contains("recent_folders = []"));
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
    app.runtime
        .resolve_file_dialog(Some(folder.path().to_owned()))
        .unwrap();
    app.settle();

    assert_eq!(app.state().image_count(), 2);
    assert!(!app.shows("open-folder-empty"));
    assert_eq!(app.recent_folder_names().len(), 1);
}

#[test]
fn closing_the_sample_library_opens_the_most_recent_folder() {
    let folder = photo_folder(TWO_PHOTOS);
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.settings.remember_folder(folder.path().to_owned());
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
            app.state().records[0].companion,
            Some(folder.path().join(jpeg_name)),
            "{jpeg_name}"
        );
    }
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
        state.records[0].rating == cull_core::Rating(3)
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

fn rating_shown_for(app: &Harness, name: &str) -> cull_core::Rating {
    let index = (0..app.state().records.len())
        .find(|&index| app.state().image_name(index) == name)
        .unwrap_or_else(|| panic!("no photo {name}"));
    app.state().records[index].rating
}

fn wait_for_rating_shown_for(app: &mut Harness, name: &str, stars: u8) {
    app.wait_until("the rating to show", |state| {
        (0..state.records.len()).any(|index| {
            state.image_name(index) == name
                && state.records[index].rating == cull_core::Rating(stars)
        })
    });
}

fn rating_on_disk(folder: &TempDir, name: &str) -> cull_core::Rating {
    let path = folder.path().join(name);
    crate::metadata::scan_sidecar(cull_core::ImageId(0), &path)
        .map_or(cull_core::Rating(0), |scanned| scanned.marks.rating)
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

    assert_eq!(rating_shown_for(&app, "b.NEF"), cull_core::Rating(0));
    assert_eq!(sidecars_in(&folder), Vec::<String>::new());
}

#[test]
fn a_rating_in_the_sidecar_beats_the_one_set_in_the_camera_when_a_folder_opens() {
    let folder = folder_of_raws_rated_in_camera(&[("a.NEF", 3), ("b.NEF", 3)]);
    std::fs::write(
        folder.path().join("a.xmp"),
        cull_meta::packet_for(&cull_meta::PhotoMetadata {
            rating: cull_core::Rating(2),
            ..cull_meta::PhotoMetadata::default()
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
    assert_eq!(rating_on_disk(&folder, "a.NEF"), cull_core::Rating(0));
}

#[test]
fn clearing_the_camera_rating_of_a_raw_that_has_no_sidecar_yet_is_kept() {
    let folder = folder_of_raws_rated_in_camera(&[("a.NEF", 3)]);
    let mut app = open(&folder);
    wait_for_rating_shown_for(&mut app, "a.NEF", 3);

    app.type_text("0");
    app.runtime.update(|state, _| state.save_before_closing());

    assert_eq!(sidecars_in(&folder), ["a.xmp"]);
    assert_eq!(rating_on_disk(&folder, "a.NEF"), cull_core::Rating(0));
}
