use super::*;
use crate::config_files::ConfigFiles;
use crate::ingest::IngestOptions;
use crate::metadata::FoldedGroup;
use crate::panels::PanelEdge;
use crate::saved_state::{OldData, StateAtStart};
use crate::state::{IngestPath, UploadMark, canonical};
use crate::thumbnails_per_row::ThumbnailsPerRow;
use std::path::Path;

const SETTINGS: &str = "settings.toml";
const DATABASE: &str = "state.sqlite";
const PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
];

const QUEUE: &str = "upload-queue.toml";
const MARKS: &str = "upload-marks.txt";

const JOB_CHOICES: &str = "metadata_template = \"/templates/match.toml\"\n\
    [general]\nthumbnails_per_row = 3.0\n\
    [ingest]\ndestination = \"/photos/match day\"\nverify = false\n";

struct OldFiles {
    config: TempDir,
    first: TempDir,
    second: TempDir,
}

fn old_files() -> OldFiles {
    let config = tempfile::tempdir().unwrap();
    let first = photo_folder(PHOTOS);
    let second = photo_folder(PHOTOS);
    let [first_path, second_path] = [&first, &second].map(|folder| canonical(folder.path()));
    let settings = format!(
        "recent_folders = [{first_path:?}, {second_path:?}]\n\
         last_opened_folder = {second_path:?}\n\
         {JOB_CHOICES}\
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
    assert_has_the_job_choices_of_the_settings(app);
}

fn assert_has_the_job_choices_of_the_settings(app: &Harness) {
    let state = app.state();
    assert_eq!(
        state.ingest.options,
        IngestOptions {
            destination: Some("/photos/match day".into()),
            verify: false,
            ..IngestOptions::default()
        }
    );
    assert_eq!(
        state.metadata_tools.active_template_file,
        Some("/templates/match.toml".into())
    );
    assert_eq!(state.browsing.grid().thumbnails_per_row().count(), 3.0);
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
    for retired in [
        "recent_folders",
        "last_opened_folder",
        "[panels]",
        "metadata_template",
        "[ingest]",
        "thumbnails_per_row",
    ] {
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

fn as_the_version_without_job_choices_left_it(database: &std::path::Path) {
    as_the_version_without_saved_uploads_left_it(database);
    let database = rusqlite::Connection::open(database).unwrap();
    database
        .execute_batch(
            "DELETE FROM imported_sources WHERE source = 'job choices in settings.toml';
             DROP TABLE ingest_options;
             DROP TABLE active_template;
             DROP TABLE thumbnails_per_row;
             PRAGMA user_version = 1;",
        )
        .unwrap();
}

#[test]
fn job_choices_are_imported_for_someone_whose_other_state_already_was() {
    let folder = photo_folder(PHOTOS);
    let mut app = open(&folder);
    app.runtime
        .update(|state, transaction| state.toggle_sidebar(transaction));
    app.runtime.state.save_before_closing();
    let Harness { runtime, config } = app;
    drop(runtime);
    as_the_version_without_job_choices_left_it(&config.path().join(DATABASE));
    let stale =
        format!("recent_folders = [\"/long/gone\"]\n{JOB_CHOICES}[panels]\nsidebar = true\n");
    std::fs::write(config.path().join(SETTINGS), stale).unwrap();

    let mut app = start_with(config);

    assert_has_the_job_choices_of_the_settings(&app);
    assert_eq!(listed_folders(&app), [canonical(folder.path())]);
    assert!(!app.state().window.panels.sidebar);
    change_a_setting(&mut app);
    let saved = app.saved_settings();
    assert!(!saved.contains("[ingest]"), "{saved}");
    let app = restart(app);
    assert_has_the_job_choices_of_the_settings(&app);
}

#[test]
fn the_template_once_kept_under_ingest_is_the_one_imported() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join(SETTINGS),
        "metadata_template = \"/templates/sidebar.toml\"\n\
         [ingest]\ntemplate = \"/templates/ingest.toml\"\n",
    )
    .unwrap();

    let app = synthetic_with_config(5, config);

    assert_eq!(
        app.state().metadata_tools.active_template_file,
        Some("/templates/ingest.toml".into())
    );
}

#[test]
fn a_restart_keeps_the_job_choices_and_no_settings_file_is_written_for_them() {
    let mut app = synthetic(5);
    app.runtime.update(|state, transaction| {
        state.set_ingest_path(IngestPath::Destination, Some("/photos/match day".into()));
        state.set_metadata_template(Some("/templates/match.toml".into()));
        state.toggle_ingest_verify();
        state.resize_thumbnails(ThumbnailsPerRow::new(3.0), None, transaction);
    });
    app.wait_for_the_settings_to_be_written();
    assert!(!app.config_file(SETTINGS).exists());

    let app = restart(app);

    assert_has_the_job_choices_of_the_settings(&app);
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

    std::fs::write(
        config.path().join(QUEUE),
        old_queue_of(Path::new("/photos/a.jpg")),
    )
    .unwrap();
    std::fs::write(config.path().join(MARKS), "cull upload marks 2\n").unwrap();

    let mut app = launch_with_config(Options::default(), config);
    assert_eq!(toast_message(&app).as_deref(), Some("State not saved"));
    assert!(app.state().uploads.jobs().is_empty());
    app.runtime
        .update(|state, transaction| state.toggle_sidebar(transaction));
    change_a_setting(&mut app);

    let saved = app.saved_settings();
    for kept in [
        "auto_advance = true",
        "recent_folders",
        "[panels]",
        "metadata_template",
        "[ingest]",
        "thumbnails_per_row = 3.0",
    ] {
        assert!(saved.contains(kept), "{kept} is missing from {saved}");
    }
    for kept in ["folder-views.toml", QUEUE, MARKS] {
        assert!(app.config_file(kept).exists(), "{kept} is gone");
    }
    assert_eq!(std::fs::read(&database).unwrap(), as_the_newer_one_left_it);
}

#[test]
fn an_old_settings_file_keeps_both_the_last_used_destination_and_its_send_options() {
    let config = tempfile::tempdir().unwrap();
    let presets: String = ["first", "agency"]
        .map(|name| {
            format!(
                "[[preset]]\nid = \"{name}-id\"\nname = \"{name}\"\nprotocol = \"ftp\"\n\
                 host = \"{name}.invalid\"\nuser = \"sender\"\n"
            )
        })
        .concat();
    std::fs::write(config.path().join("upload-presets.toml"), presets).unwrap();
    std::fs::write(
        config.path().join(SETTINGS),
        "[uploads]\nlast_destination = \"agency\"\n\
         [uploads.options.agency]\nnext_sequence = 42\n",
    )
    .unwrap();

    let app = launch_with_config(Options::default(), config);

    let state = app.state();
    assert_eq!(state.default_destination_name().as_deref(), Some("agency"));
    assert_eq!(
        state
            .uploads_ui
            .send_options_for(Some("agency"))
            .next_sequence,
        42
    );
}

fn old_queue_of(photo: &Path) -> String {
    let sent = photo.with_file_name("b.jpg");
    format!(
        r#"version = 1

[[job]]
photo = {photo:?}
destination_name = "agency"
if_exists = "skip"
local_path = {photo:?}
phase = "failed"
failure = "login refused"

[job.planned]
source = {photo:?}
remote_file_name = "a.jpg"
content = {{ kind = "original" }}

[job.destination]
protocol = "ftp"
host = "127.0.0.1"
port = 1
username = "photographer"
remote_directory = ""
passive_mode = true
credential = {{ type = "keychain", account = "an-old-queue" }}

[[sent]]
destination = "agency"
photo = {sent:?}
"#
    )
}

fn as_the_version_without_saved_uploads_left_it(database: &Path) {
    let database = rusqlite::Connection::open(database).unwrap();
    database
        .execute_batch(
            "DELETE FROM imported_sources WHERE source LIKE 'upload-%';
             DROP TABLE upload_queue;
             DROP TABLE upload_marks;
             DROP TABLE destinations;
             DROP TABLE known_hosts;
             DROP TABLE last_crop_shape;
             DROP TABLE watched_folders;
             PRAGMA user_version = 2;",
        )
        .unwrap();
}

fn queued_names(app: &Harness) -> Vec<String> {
    (app.state().uploads.jobs().iter())
        .map(|job| job.file_name.clone())
        .collect()
}

fn marks_of(app: &Harness, folder: &TempDir) -> [Option<UploadMark>; 2] {
    let folder = canonical(folder.path());
    ["a.jpg", "b.jpg"].map(|name| app.state().uploads.marks.mark_of(&folder.join(name)))
}

#[test]
fn an_old_queue_and_marks_are_imported_once_and_a_queue_written_again_is_ignored() {
    let folder = photo_folder(PHOTOS);
    let Harness { runtime, config } = open(&folder);
    drop(runtime);
    as_the_version_without_saved_uploads_left_it(&config.path().join(DATABASE));
    let [a, b] = ["a.jpg", "b.jpg"].map(|name| canonical(folder.path()).join(name));
    std::fs::write(config.path().join(QUEUE), old_queue_of(&a)).unwrap();
    let marks = format!("cull upload marks 1\nfailed {}\n", b.display());
    std::fs::write(config.path().join(MARKS), marks).unwrap();

    let app = start_with(config);

    assert_eq!(queued_names(&app), ["a.jpg"]);
    let expected = [Some(UploadMark::Failed), Some(UploadMark::Failed)];
    assert_eq!(marks_of(&app, &folder), expected);
    assert!(!app.config_file(QUEUE).exists());
    assert!(!app.config_file(MARKS).exists());
    let written_again = old_queue_of(&b);
    std::fs::write(app.config_file(QUEUE), &written_again).unwrap();

    let app = restart(app);

    assert_eq!(queued_names(&app), ["a.jpg"]);
    assert_eq!(marks_of(&app, &folder), expected);
    assert_eq!(
        std::fs::read_to_string(app.config_file(QUEUE)).unwrap(),
        written_again
    );
}

#[test]
fn photos_sent_before_marks_could_be_read_are_marked_sent() {
    let folder = photo_folder(PHOTOS);
    let config = tempfile::tempdir().unwrap();
    let [a, _] = ["a.jpg", "b.jpg"].map(|name| canonical(folder.path()).join(name));
    std::fs::write(config.path().join(QUEUE), old_queue_of(&a)).unwrap();
    std::fs::write(config.path().join(MARKS), "not marks").unwrap();
    let options = Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    };

    let mut app = launch_with_config(options, config);
    app.wait_until_the_folder_is_shown();

    assert!(app.config_file("upload-marks.txt.bad").exists());
    let expected = [Some(UploadMark::Failed), Some(UploadMark::Sent)];
    assert_eq!(marks_of(&app, &folder), expected);
    let app = restart(app);
    assert_eq!(marks_of(&app, &folder), expected);
}

#[test]
fn a_run_that_may_not_write_leaves_the_database_alone() {
    let folder = tempfile::tempdir().unwrap();
    let config = ConfigFiles::in_directory(folder.path(), false);

    let restored =
        StateAtStart::open_for(&config).import_and_load(&config, OldData::RetryNextStart);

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
        state.set_metadata_template(Some(awkward.clone()));
        state.set_ingest_path(IngestPath::Backup, Some(awkward.clone()));
    });

    let app = restart_without_a_folder(app);

    let state = app.state();
    assert_eq!(
        state.metadata_tools.recent_templates.recent,
        std::slice::from_ref(&awkward)
    );
    assert_eq!(
        state.metadata_tools.active_template_file,
        Some(awkward.clone())
    );
    assert_eq!(state.ingest.options.backup, Some(awkward));
}

#[cfg(target_os = "linux")]
fn restart_without_a_folder(mut app: Harness) -> Harness {
    app.runtime.state.save_before_closing();
    let Harness { runtime, config } = app;
    drop(runtime);
    launch_with_config(Options::default(), config)
}
