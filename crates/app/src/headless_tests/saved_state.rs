use super::*;
use crate::config_files::ConfigFiles;
use crate::metadata::FoldedGroup;
use crate::panels::PanelEdge;
use crate::saved_state::StateAtStart;
use crate::state::canonical;

const SETTINGS: &str = "settings.toml";
const DATABASE: &str = "state.sqlite";
const PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
];

struct OldFiles {
    config: TempDir,
    first: TempDir,
    second: TempDir,
}

// The files of a PhotoRig that kept its state in TOML: two folders listed, the second opened last.
fn old_files() -> OldFiles {
    let config = tempfile::tempdir().unwrap();
    let first = photo_folder(PHOTOS);
    let second = photo_folder(PHOTOS);
    let [first_path, second_path] = [&first, &second].map(|folder| canonical(folder.path()));
    let settings = format!(
        "recent_folders = [{first_path:?}, {second_path:?}]\n\
         last_opened_folder = {second_path:?}\n\
         [panels]\nsidebar = false\nmetadata_width = 400.0\n"
    );
    let views = format!("[[folder]]\npath = {second_path:?}\ncursor = \"b.jpg\"\n");
    std::fs::write(config.path().join(SETTINGS), settings).unwrap();
    std::fs::write(config.path().join("folder-views.toml"), views).unwrap();
    std::fs::write(
        config.path().join("sidebar.toml"),
        "open_groups = [\"location\"]\n",
    )
    .unwrap();
    OldFiles {
        config,
        first,
        second,
    }
}

fn start_with(config: TempDir) -> Harness {
    let mut app = launch_with_config(Options::default(), config);
    app.wait_until_the_folder_is_shown();
    app
}

fn listed_folders(app: &Harness) -> Vec<PathBuf> {
    (app.state().folder_list.rows().iter())
        .map(|row| row.path.clone())
        .collect()
}

fn cursor_name(app: &Harness) -> String {
    app.state().photos.image_name(app.state().browsing.cursor())
}

fn assert_shows_what_the_old_files_held(app: &Harness, first: &TempDir, second: &TempDir) {
    let state = app.state();
    let folders = [first, second].map(|folder| canonical(folder.path()));
    assert_eq!(listed_folders(app), folders);
    assert_eq!(state.folder.path.as_ref(), Some(&folders[1]));
    assert_eq!(cursor_name(app), "b.jpg");
    assert!(!state.window.panels.sidebar);
    assert_eq!(state.window.panels.length_of(PanelEdge::Metadata), 400.0);
    assert!(
        state
            .sidebar_layout
            .open_groups
            .contains(&FoldedGroup::Location)
    );
}

fn toast_message(app: &Harness) -> Option<String> {
    app.state()
        .notices
        .toast()
        .map(|toast| toast.message.clone())
}

fn change_a_setting(app: &mut Harness) {
    app.runtime.update(|state, _| state.toggle_auto_advance());
    app.wait_for_the_settings_to_be_written();
}

#[test]
fn the_old_state_files_are_imported_once_and_their_stale_copies_ignored_from_then_on() {
    let OldFiles {
        config,
        first,
        second,
    } = old_files();
    let stale_settings = std::fs::read_to_string(config.path().join(SETTINGS)).unwrap();

    let mut app = start_with(config);

    assert_shows_what_the_old_files_held(&app, &first, &second);
    assert!(!app.config_file("folder-views.toml").exists());
    assert!(!app.config_file("sidebar.toml").exists());
    change_a_setting(&mut app);
    let saved = app.saved_settings();
    for retired in ["recent_folders", "last_opened_folder", "[panels]"] {
        assert!(!saved.contains(retired), "{retired} is still in {saved}");
    }

    app.runtime.update(|state, transaction| {
        state.close_folder(&canonical(first.path()), transaction);
    });
    app.settle();
    std::fs::write(app.config_file(SETTINGS), stale_settings).unwrap();
    std::fs::write(app.config_file("sidebar.toml"), "open_groups = []\n").unwrap();
    let app = restart(app);

    assert_eq!(listed_folders(&app), [canonical(second.path())]);
    assert!(
        app.state()
            .sidebar_layout
            .open_groups
            .contains(&FoldedGroup::Location)
    );
}

#[cfg(unix)]
#[test]
fn a_read_only_settings_file_is_imported_once_and_keeps_its_old_keys() {
    use std::os::unix::fs::PermissionsExt;

    let OldFiles {
        config,
        first,
        second,
    } = old_files();
    let dotfiles = tempfile::tempdir().unwrap();
    let linked = dotfiles.path().join(SETTINGS);
    std::fs::rename(config.path().join(SETTINGS), &linked).unwrap();
    std::os::unix::fs::symlink(&linked, config.path().join(SETTINGS)).unwrap();
    let written_by_the_old_version = std::fs::read_to_string(&linked).unwrap();
    let read_only = std::fs::Permissions::from_mode(0o555);
    std::fs::set_permissions(dotfiles.path(), read_only).unwrap();

    let mut app = start_with(config);
    assert_shows_what_the_old_files_held(&app, &first, &second);
    app.runtime.update(|state, transaction| {
        state.close_folder(&canonical(first.path()), transaction);
    });
    change_a_setting(&mut app);
    let app = restart(app);

    std::fs::set_permissions(dotfiles.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(listed_folders(&app), [canonical(second.path())]);
    assert_eq!(
        std::fs::read_to_string(&linked).unwrap(),
        written_by_the_old_version
    );
}

#[test]
fn a_restart_keeps_the_folder_list_the_panels_and_the_views() {
    let first = photo_folder(PHOTOS);
    let second = photo_folder(PHOTOS);
    let mut app = open(&first);
    app.runtime.update(|state, transaction| {
        state.open_folder(second.path(), transaction);
    });
    app.wait_until_the_folder_is_shown();
    app.click("c1");
    app.runtime.update(|state, transaction| {
        state.toggle_sidebar(transaction);
        state.resize_panel(PanelEdge::Metadata, 420.0);
        state.keep_panel_sizes();
    });
    let listed = listed_folders(&app);

    let app = restart(app);

    assert_eq!(listed_folders(&app), listed);
    assert_eq!(app.state().folder.path, Some(canonical(second.path())));
    assert_eq!(cursor_name(&app), "b.jpg");
    assert!(!app.state().window.panels.sidebar);
    assert_eq!(
        app.state().window.panels.length_of(PanelEdge::Metadata),
        420.0
    );
}

#[test]
fn an_unreadable_old_file_is_set_aside_and_the_others_are_still_imported() {
    let OldFiles {
        config,
        first,
        second: _second,
    } = old_files();
    std::fs::write(config.path().join("sidebar.toml"), "open_groups = 7").unwrap();

    let app = start_with(config);

    assert!(app.config_file("sidebar.toml.bad").exists());
    assert!(app.state().sidebar_layout.open_groups.is_empty());
    assert_eq!(listed_folders(&app)[0], canonical(first.path()));
    assert_eq!(cursor_name(&app), "b.jpg");
}

#[test]
fn a_damaged_database_is_kept_aside_with_a_message_and_a_new_one_takes_its_place() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(config.path().join(DATABASE), [0x5a; 4096]).unwrap();
    std::fs::write(config.path().join("state.sqlite-wal"), "its log").unwrap();

    let mut app = synthetic_with_config(5, config);

    assert_eq!(
        toast_message(&app).as_deref(),
        Some("Saved state was damaged")
    );
    assert_eq!(
        std::fs::read(app.config_file("state.sqlite.bad")).unwrap(),
        [0x5a; 4096]
    );
    assert!(app.config_file("state.sqlite.bad-wal").exists());
    app.runtime
        .update(|state, transaction| state.toggle_sidebar(transaction));
    let app = restart(app);
    assert!(!app.state().window.panels.sidebar);
}

#[test]
fn a_database_from_a_newer_photorig_is_left_alone_and_the_old_keys_stay_in_the_settings() {
    let OldFiles { config, .. } = old_files();
    let database = config.path().join(DATABASE);
    let newer = rusqlite::Connection::open(&database).unwrap();
    newer.pragma_update(None, "user_version", 999).unwrap();
    drop(newer);
    let as_the_newer_one_left_it = std::fs::read(&database).unwrap();

    let mut app = launch_with_config(Options::default(), config);
    assert_eq!(toast_message(&app).as_deref(), Some("State not saved"));
    app.runtime
        .update(|state, transaction| state.toggle_sidebar(transaction));
    change_a_setting(&mut app);

    let saved = app.saved_settings();
    for kept in ["auto_advance = true", "recent_folders", "[panels]"] {
        assert!(saved.contains(kept), "{kept} is missing from {saved}");
    }
    assert!(app.config_file("folder-views.toml").exists());
    assert_eq!(std::fs::read(&database).unwrap(), as_the_newer_one_left_it);
}

#[test]
fn a_run_that_may_not_write_leaves_the_database_alone() {
    let folder = tempfile::tempdir().unwrap();
    let config = ConfigFiles::in_directory(folder.path(), false);

    let restored = StateAtStart::open_for(&config).import_and_load(&config, None);

    assert!(!restored.writer.saves());
    assert!(!folder.path().join(DATABASE).exists());
}

#[cfg(target_os = "linux")]
#[test]
fn a_path_that_is_not_unicode_comes_back_byte_for_byte() {
    use std::os::unix::ffi::OsStrExt;

    let awkward = PathBuf::from(std::ffi::OsStr::from_bytes(b"/templates/caf\xe9.toml"));
    let mut app = launch(Options::default());
    app.runtime.update(|state, _| {
        (state.metadata_tools.recent_templates).remember(awkward.clone());
        state.save_recent_templates();
    });

    let app = restart_without_a_folder(app);

    let templates = &app.state().metadata_tools.recent_templates;
    assert_eq!(templates.recent, [awkward]);
}

#[cfg(target_os = "linux")]
fn restart_without_a_folder(mut app: Harness) -> Harness {
    app.runtime.state.save_before_closing();
    let Harness { runtime, config } = app;
    drop(runtime);
    launch_with_config(Options::default(), config)
}
