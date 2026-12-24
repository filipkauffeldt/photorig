use std::path::Path;

use photorig_transfer::{DestinationPreset, PresetFile, TransferError, fresh_preset_id, keychain};
use rusqlite::{OptionalExtension, params};

use crate::database::{StateDatabase, StateError};
use crate::rows::Writing;

const OLD_FILE_IMPORT: &str = "upload-presets.toml";

/// A saved upload destination, and how the app sends to it, as the app keeps that.
#[derive(Debug, Clone, PartialEq)]
pub struct DestinationRow {
    pub preset: DestinationPreset,
    pub send_options: Option<String>,
}

/// A destination taken from the old file without an id, whose password did not follow its new one.
#[derive(Debug)]
pub struct PasswordNotMoved {
    pub destination: String,
    pub failure: TransferError,
}

impl StateDatabase {
    /// The saved destinations, the one saved last at the end.
    pub fn destinations(&self) -> Result<Vec<DestinationRow>, StateError> {
        let mut statement = self
            .connection
            .prepare("SELECT preset, options FROM destinations ORDER BY rowid")?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?;
        let mut destinations = Vec::new();
        for row in rows {
            let (preset, send_options) = row?;
            if let Ok(preset) = toml::from_str(&preset) {
                destinations.push(DestinationRow {
                    preset,
                    send_options,
                });
            }
        }
        Ok(destinations)
    }

    /// Saves destinations taken from another database. Its record of what was sent does not come
    /// along, so auto-send is off: a tagged photo must not go out twice.
    pub fn save_without_auto_send(&mut self, rows: Vec<DestinationRow>) -> Result<(), StateError> {
        self.write(|writing| {
            for mut row in rows {
                row.preset.auto_send_tagged = false;
                writing.save_destination(&row.preset, row.send_options.as_deref())?;
            }
            Ok(())
        })
    }

    pub fn destinations_are_imported(&self) -> Result<bool, StateError> {
        self.is_imported(OLD_FILE_IMPORT)
    }

    /// Takes in the old presets file, then deletes it. Whichever program is first does this once.
    pub fn import_destinations(
        &mut self,
        old_file: Option<&Path>,
    ) -> Result<Vec<PasswordNotMoved>, StateError> {
        if self.destinations_are_imported()? {
            return Ok(Vec::new());
        }
        let mut taken = TakenDestinations::default();
        self.write(|writing| {
            if !writing.is_imported(OLD_FILE_IMPORT)? {
                taken = writing.take_the_old_destinations(old_file)?;
                writing.record_import(OLD_FILE_IMPORT)?;
            }
            Ok::<_, StateError>(())
        })?;
        // Only now that the database has them. A file that cannot be deleted is not read again.
        for account in &taken.accounts_left_behind {
            keychain::delete_password(account).ok();
        }
        if let Some(file) = taken.file_to_delete {
            std::fs::remove_file(file).ok();
        }
        Ok(taken.passwords_not_moved)
    }
}

#[derive(Default)]
struct TakenDestinations<'path> {
    file_to_delete: Option<&'path Path>,
    accounts_left_behind: Vec<String>,
    passwords_not_moved: Vec<PasswordNotMoved>,
}

impl Writing<'_> {
    /// Saves the destination over any with its id or its name, and lists it last. Without
    /// `send_options` it keeps those it had. Only one destination is the default one.
    pub fn save_destination(
        &self,
        preset: &DestinationPreset,
        send_options: Option<&str>,
    ) -> Result<(), StateError> {
        let kept: Option<(Option<String>, Option<String>)> = self
            .transaction
            .query_row(
                "SELECT options, imported_as FROM destinations WHERE id = ?1",
                [&preset.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (kept_options, imported_as) = kept.unwrap_or_default();
        self.transaction.execute(
            "DELETE FROM destinations WHERE id = ?1 OR name = ?2",
            [&preset.id, &preset.name],
        )?;
        if preset.default_destination {
            self.unmark_the_default_destination()?;
        }
        self.insert_destination(
            preset,
            send_options.or(kept_options.as_deref()),
            imported_as.as_deref(),
        )
    }

    /// False when no destination with that id is saved.
    pub fn change_destination(
        &self,
        id: &str,
        change: impl FnOnce(&mut DestinationPreset),
    ) -> Result<bool, StateError> {
        let saved: Option<String> = self
            .transaction
            .query_row(
                "SELECT preset FROM destinations WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(mut preset) = saved.and_then(|saved| toml::from_str(&saved).ok()) else {
            return Ok(false);
        };
        change(&mut preset);
        self.save_destination(&preset, None)?;
        Ok(true)
    }

    pub fn has_destination(&self, id: &str) -> Result<bool, StateError> {
        let found = self
            .transaction
            .query_row("SELECT 1 FROM destinations WHERE id = ?1", [id], |_| Ok(()))
            .optional()?;
        Ok(found.is_some())
    }

    /// Does nothing for a destination that is no longer saved.
    pub fn set_send_options(&self, id: &str, send_options: &str) -> Result<(), StateError> {
        self.transaction.execute(
            "UPDATE destinations SET options = ?2 WHERE id = ?1",
            [id, send_options],
        )?;
        Ok(())
    }

    /// For options that were kept under the name a destination had in the old presets file. They go
    /// to the destination taken from that name, whatever it is called now, unless it has its own.
    pub fn set_send_options_of_imported(
        &self,
        old_name: &str,
        send_options: &str,
    ) -> Result<(), StateError> {
        self.transaction.execute(
            "UPDATE destinations SET options = ?2 WHERE imported_as = ?1 AND options IS NULL",
            [old_name, send_options],
        )?;
        Ok(())
    }

    pub fn remove_destination(&self, id: &str) -> Result<(), StateError> {
        self.transaction
            .execute("DELETE FROM destinations WHERE id = ?1", [id])?;
        Ok(())
    }

    fn take_the_old_destinations<'path>(
        &self,
        old_file: Option<&'path Path>,
    ) -> Result<TakenDestinations<'path>, StateError> {
        let mut taken = TakenDestinations::default();
        let Some(old_file) = old_file else {
            return Ok(taken);
        };
        for mut preset in PresetFile::load(old_file)?.presets {
            if preset.id.is_empty() {
                preset.id = fresh_preset_id();
                match keychain::copy_password(&preset.name, &preset.id) {
                    Ok(()) => taken.accounts_left_behind.push(preset.name.clone()),
                    Err(failure) => taken.passwords_not_moved.push(PasswordNotMoved {
                        destination: preset.name.clone(),
                        failure,
                    }),
                }
            }
            self.insert_destination(&preset, None, Some(&preset.name))?;
        }
        taken.file_to_delete = Some(old_file);
        Ok(taken)
    }

    fn insert_destination(
        &self,
        preset: &DestinationPreset,
        send_options: Option<&str>,
        imported_as: Option<&str>,
    ) -> Result<(), StateError> {
        let encoded = toml::to_string(&preset.without_a_pasted_password())
            .expect("a destination always encodes as TOML");
        self.transaction.execute(
            "INSERT INTO destinations VALUES (?1, ?2, ?3, ?4, ?5)",
            params![preset.id, preset.name, encoded, send_options, imported_as],
        )?;
        Ok(())
    }

    fn unmark_the_default_destination(&self) -> Result<(), StateError> {
        let saved: Vec<(i64, String)> = self
            .transaction
            .prepare("SELECT rowid, preset FROM destinations")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (row, preset) in saved {
            let Ok(mut preset) = toml::from_str::<DestinationPreset>(&preset) else {
                continue;
            };
            if preset.default_destination {
                preset.default_destination = false;
                let encoded =
                    toml::to_string(&preset).expect("a destination always encodes as TOML");
                self.transaction.execute(
                    "UPDATE destinations SET preset = ?2 WHERE rowid = ?1",
                    params![row, encoded],
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use photorig_transfer::Protocol;

    use super::*;
    use crate::database::open_or_start_over;

    fn database(folder: &tempfile::TempDir) -> StateDatabase {
        open_or_start_over(&folder.path().join("state.sqlite"))
            .unwrap()
            .database
    }

    fn destination(id: &str, name: &str) -> DestinationPreset {
        DestinationPreset {
            id: id.into(),
            name: name.into(),
            protocol: Protocol::Sftp,
            host: "shoot.example".into(),
            port: None,
            user: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            auth: Default::default(),
            pinned_certificate: None,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
        }
    }

    fn save(database: &mut StateDatabase, preset: &DestinationPreset, options: Option<&str>) {
        database
            .write(|writing| writing.save_destination(preset, options))
            .map_err(|failure: StateError| failure)
            .unwrap();
    }

    fn names_and_options(database: &StateDatabase) -> Vec<(String, Option<String>)> {
        (database.destinations().unwrap().into_iter())
            .map(|row| (row.preset.name, row.send_options))
            .collect()
    }

    #[test]
    fn a_destination_keeps_its_send_options_through_a_rename_and_loses_them_when_removed() {
        let folder = tempfile::tempdir().unwrap();
        let mut database = database(&folder);
        save(&mut database, &destination("1", "agency"), Some("options"));
        save(&mut database, &destination("2", "desk"), None);

        save(&mut database, &destination("1", "wire"), None);

        assert_eq!(
            names_and_options(&database),
            [
                ("desk".into(), None),
                ("wire".into(), Some("options".into()))
            ]
        );
        database
            .write(|writing| writing.remove_destination("1"))
            .map_err(|failure: StateError| failure)
            .unwrap();
        save(&mut database, &destination("1", "wire"), None);
        assert_eq!(names_and_options(&database)[1], ("wire".into(), None));
    }

    #[test]
    fn a_password_pasted_into_the_host_never_reaches_the_database() {
        let folder = tempfile::tempdir().unwrap();
        let mut database = database(&folder);
        let pasted = DestinationPreset {
            host: "sftp://photographer:open-sesame@shoot.example:22/incoming".into(),
            ..destination("1", "agency")
        };

        save(&mut database, &pasted, None);

        assert_eq!(
            database.destinations().unwrap()[0].preset.host,
            "sftp://photographer@shoot.example:22/incoming"
        );
        for file in std::fs::read_dir(folder.path()).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(11).any(|window| window == b"open-sesame"));
        }
    }

    #[test]
    fn the_old_presets_file_is_taken_in_once_with_its_ids_and_then_deleted() {
        keychain::use_in_memory_store();
        keychain::store_password("by-name", "secret").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let old_file = folder.path().join("upload-presets.toml");
        let old = r#"
            [[preset]]
            id = "18c2f0a1b3d4e5f6-kept as written"
            name = "agency"
            protocol = "ftp"
            host = "ftp.example"
            user = "photographer"

            [[preset]]
            name = "by-name"
            protocol = "ftp"
            host = "ftp.example"
            user = "photographer"
        "#;
        std::fs::write(&old_file, old).unwrap();
        let mut database = database(&folder);

        database.import_destinations(Some(&old_file)).unwrap();

        assert!(!old_file.exists());
        let ids: Vec<String> = (database.destinations().unwrap().into_iter())
            .map(|row| row.preset.id)
            .collect();
        assert_eq!(ids[0], "18c2f0a1b3d4e5f6-kept as written");
        assert_eq!(keychain::password(&ids[1]).unwrap(), "secret");
        assert!(keychain::password("by-name").is_err());

        std::fs::write(&old_file, old.replace("agency", "back again")).unwrap();
        database.import_destinations(Some(&old_file)).unwrap();

        assert_eq!(names_and_options(&database)[0].0, "agency");
        assert!(old_file.exists());
    }
}
