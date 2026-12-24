use std::path::Path;

use photorig_core::Channel;
use photorig_state::{DestinationRow, StateError};

use crate::config_files::{KEYMAP_FILE, SETTINGS_FILE, STATE_DATABASE_FILE, TEMPLATES_FOLDER};

/// Starts a branch's local build from what PhotoRig Dev has set up, the first time it runs.
/// Nothing that records or queues a send comes along, so no photo can go out twice.
pub(crate) fn copy_from_dev_on_the_first_run(config_root: &Path, data_root: &Path, branch: &str) {
    let local = Channel::Local.data_folder(branch);
    let local_config = config_root.join(&local);
    if local_config.exists() || std::fs::create_dir_all(&local_config).is_err() {
        return;
    }
    let dev = Channel::Dev.data_folder(branch);
    let dev_config = config_root.join(&dev);
    for file in [SETTINGS_FILE, KEYMAP_FILE] {
        std::fs::copy(dev_config.join(file), local_config.join(file)).ok();
    }
    copy_the_files_in(
        &dev_config.join(TEMPLATES_FOLDER),
        &local_config.join(TEMPLATES_FOLDER),
    );
    let destinations =
        photorig_state::destinations_saved_in(&data_root.join(dev).join(STATE_DATABASE_FILE));
    save_without_auto_send(
        destinations,
        &data_root.join(local).join(STATE_DATABASE_FILE),
    )
    .ok();
}

fn copy_the_files_in(from: &Path, to: &Path) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    if std::fs::create_dir_all(to).is_err() {
        return;
    }
    for entry in entries.flatten() {
        std::fs::copy(entry.path(), to.join(entry.file_name())).ok();
    }
}

// Without the marks of what Dev already sent, auto-send would send a tagged photo again.
fn save_without_auto_send(rows: Vec<DestinationRow>, database: &Path) -> Result<(), StateError> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut database = photorig_state::open_or_start_over(database)?.database;
    database.write(|writing| {
        for mut row in rows {
            row.preset.auto_send_tagged = false;
            writing.save_destination(&row.preset, row.send_options.as_deref())?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use photorig_transfer::DestinationPreset;

    use super::*;

    const BRANCH: &str = "feature/crop-tool";

    struct Folders {
        _root: tempfile::TempDir,
        config: PathBuf,
        data: PathBuf,
    }

    impl Folders {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            Self {
                config: root.path().join("config"),
                data: root.path().join("data"),
                _root: root,
            }
        }

        fn write(&self, relative: &str, contents: &str) {
            let path = self.config.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }

        fn copy_from_dev(&self) {
            copy_from_dev_on_the_first_run(&self.config, &self.data, BRANCH);
        }

        fn local_config(&self) -> PathBuf {
            self.config.join(Channel::Local.data_folder(BRANCH))
        }

        fn local_database(&self) -> PathBuf {
            let folder = self.data.join(Channel::Local.data_folder(BRANCH));
            folder.join(STATE_DATABASE_FILE)
        }

        fn save_a_dev_destination(&self) {
            let preset: DestinationPreset = toml::from_str(
                r#"
                    id = "1"
                    name = "agency"
                    protocol = "sftp"
                    host = "shoot.example"
                    user = "photographer"
                    auto_send_tagged = true
                "#,
            )
            .unwrap();
            let path = self.data.join("photorig-dev").join(STATE_DATABASE_FILE);
            let mut database = photorig_state::open_or_start_over(&path).unwrap().database;
            database
                .write(|writing| writing.save_destination(&preset, Some("options")))
                .map_err(|failure: StateError| failure)
                .unwrap();
        }
    }

    #[test]
    fn a_new_branch_takes_devs_setup_but_nothing_that_could_send_a_photo_again() {
        let folders = Folders::new();
        folders.write("photorig/settings.toml", "release");
        folders.write("photorig-dev/settings.toml", "settings");
        folders.write("photorig-dev/keymap.toml", "keys");
        folders.write("photorig-dev/templates/match.xmp", "template");
        folders.write("photorig-dev/upload-queue.toml", "queue");
        folders.write("photorig-dev/upload-marks.txt", "marks");
        folders.write("photorig-dev/ingest-ledger.sqlite", "ledger");
        folders.save_a_dev_destination();

        folders.copy_from_dev();

        let local = folders.local_config();
        let copied = |file: &str| std::fs::read_to_string(local.join(file)).ok();
        assert_eq!(copied("settings.toml").as_deref(), Some("settings"));
        assert_eq!(copied("keymap.toml").as_deref(), Some("keys"));
        assert_eq!(copied("templates/match.xmp").as_deref(), Some("template"));
        for left_behind in [
            "upload-queue.toml",
            "upload-marks.txt",
            "ingest-ledger.sqlite",
        ] {
            assert_eq!(copied(left_behind), None, "{left_behind}");
        }
        let destinations = photorig_state::destinations_saved_in(&folders.local_database());
        assert_eq!(destinations.len(), 1);
        assert_eq!(destinations[0].preset.name, "agency");
        assert_eq!(destinations[0].send_options.as_deref(), Some("options"));
        assert!(!destinations[0].preset.auto_send_tagged);
    }

    #[test]
    fn a_branch_that_has_run_before_keeps_what_it_has() {
        let folders = Folders::new();
        folders.copy_from_dev();
        folders.write("photorig-dev/settings.toml", "settings");
        folders.save_a_dev_destination();

        folders.copy_from_dev();

        assert!(!folders.local_config().join("settings.toml").exists());
        assert!(!folders.local_database().exists());
    }

    #[test]
    fn a_branch_starts_empty_when_devs_database_is_newer() {
        let folders = Folders::new();
        folders.save_a_dev_destination();
        let database = folders.data.join("photorig-dev").join(STATE_DATABASE_FILE);
        rusqlite::Connection::open(&database)
            .unwrap()
            .pragma_update(None, "user_version", 9999)
            .unwrap();

        folders.copy_from_dev();

        assert!(folders.local_config().is_dir());
        assert!(!folders.local_database().exists());
    }
}
