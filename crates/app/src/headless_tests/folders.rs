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
fn a_folder_opens_with_the_photos_of_its_date_subfolders() {
    let shoot = tempfile::tempdir().unwrap();
    for (name, second) in [("2026-12-01/a.jpg", "00"), ("2026-12-02/b.jpg", "01")] {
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

    assert_eq!(app.visible_names(), ["a.jpg", "b.jpg"]);
}
