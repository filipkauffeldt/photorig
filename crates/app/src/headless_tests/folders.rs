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
fn a_folder_opens_with_only_its_own_photos_and_its_subfolders_open_from_the_sidebar() {
    let shoot = tempfile::tempdir().unwrap();
    for (name, second) in [
        ("top.jpg", "00"),
        ("2026-12-01/a.jpg", "01"),
        ("2026-12-02/b.jpg", "02"),
        ("2026-12-02/c.jpg", "03"),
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
    let subfolders: Vec<(String, usize)> = app
        .state()
        .subfolders
        .iter()
        .map(|subfolder| (subfolder.name.clone(), subfolder.photo_count))
        .collect();
    assert_eq!(
        subfolders,
        [
            ("2026-12-01".to_owned(), 1),
            ("2026-12-02".to_owned(), 2),
            ("Export".to_owned(), 1)
        ]
    );

    app.click("subfolder1");

    assert_eq!(app.visible_names(), ["b.jpg", "c.jpg"]);
    assert!(app.state().subfolders.is_empty());
}

#[test]
fn a_folder_without_subfolders_lists_none() {
    let folder = photo_folder(TWO_PHOTOS);

    let app = open(&folder);

    assert!(app.state().subfolders.is_empty());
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
