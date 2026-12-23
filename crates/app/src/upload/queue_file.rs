use std::path::{Path, PathBuf};

use photorig_transfer::{Credential, IfExists, KeyPassphrase, Protocol, ResolvedDestination};
use serde::{Deserialize, Serialize};

use crate::config_files;
use crate::send::SavedPlannedFile;

pub(crate) const KEPT_SENT_RECORDS: usize = 10_000;

const FORMAT_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub(crate) enum QueueFileError {
    #[error("cannot read {}: {source}", photorig_core::path::display_path(path))]
    Unreadable {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "{} is not a readable queue: {message}",
        photorig_core::path::display_path(path)
    )]
    Corrupt { path: PathBuf, message: String },
    #[error(
        "{} was written by a newer PhotoRig (format {found})",
        photorig_core::path::display_path(path)
    )]
    FromANewerVersion { path: PathBuf, found: u32 },
    #[error("cannot write {}: {source}", photorig_core::path::display_path(path))]
    Unwritable {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot encode the queue: {message}")]
    Unencodable { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct QueueFile {
    #[serde(default = "current_version")]
    version: u32,
    #[serde(default, rename = "job")]
    pub(crate) jobs: Vec<SavedJob>,
    #[serde(default, rename = "sent")]
    pub(crate) sent: Vec<SentRecord>,
}

fn current_version() -> u32 {
    FORMAT_VERSION
}

fn taken_to_have_sent_bytes() -> bool {
    true
}

impl QueueFile {
    pub(crate) fn new(jobs: Vec<SavedJob>, sent: Vec<SentRecord>) -> Self {
        Self {
            version: FORMAT_VERSION,
            jobs,
            sent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedJob {
    #[serde(with = "crate::saved_path")]
    pub(crate) photo: PathBuf,
    pub(crate) planned: SavedPlannedFile,
    pub(crate) destination_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) preset_id: Option<String>,
    pub(crate) destination: SavedDestination,
    pub(crate) if_exists: IfExists,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) log_folder: Option<PathBuf>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) copy_folder: Option<PathBuf>,
    #[serde(with = "crate::saved_path")]
    pub(crate) local_path: PathBuf,
    #[serde(default)]
    pub(crate) is_temporary: bool,
    pub(crate) phase: SavedPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) failure: Option<String>,
    #[serde(default)]
    pub(crate) attempts: u32,
    // A file from before this was kept may hold a half-sent job.
    #[serde(default = "taken_to_have_sent_bytes")]
    pub(crate) has_sent_bytes: bool,
    // Set while its files are renamed or moved, when the paths above cannot be trusted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) moving: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SavedPhase {
    Queued,
    Sending,
    Retrying,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedDestination {
    protocol: Protocol,
    host: String,
    port: u16,
    username: String,
    remote_directory: String,
    passive_mode: bool,
    credential: SavedCredential,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned_certificate: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum SavedCredential {
    Keychain {
        account: String,
    },
    KeyFile {
        #[serde(with = "crate::saved_path")]
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passphrase_account: Option<String>,
    },
    SshAgent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SentRecord {
    pub(crate) destination: String,
    #[serde(with = "crate::saved_path")]
    pub(crate) photo: PathBuf,
}

impl SavedDestination {
    pub(crate) fn of(destination: &ResolvedDestination) -> Option<Self> {
        let credential = match &destination.credential {
            Credential::Keychain { account } => SavedCredential::Keychain {
                account: account.clone(),
            },
            Credential::KeyFile { path, passphrase } => SavedCredential::KeyFile {
                path: path.clone(),
                passphrase_account: match passphrase {
                    KeyPassphrase::Keychain { account } => Some(account.clone()),
                    KeyPassphrase::NotGiven => None,
                    KeyPassphrase::Typed(_) => return None,
                },
            },
            Credential::Agent { .. } => SavedCredential::SshAgent,
            Credential::Password(_) => return None,
        };
        Some(Self {
            protocol: destination.protocol,
            host: destination.host.clone(),
            port: destination.port,
            username: destination.username.clone(),
            remote_directory: destination.remote_directory.clone(),
            passive_mode: destination.passive_mode,
            credential,
            pinned_certificate: destination.pinned_certificate.clone(),
        })
    }

    pub(crate) fn resolve(self) -> ResolvedDestination {
        let credential = match self.credential {
            SavedCredential::Keychain { account } => Credential::Keychain { account },
            SavedCredential::KeyFile {
                path,
                passphrase_account,
            } => Credential::KeyFile {
                path,
                passphrase: passphrase_account.map_or(KeyPassphrase::NotGiven, |account| {
                    KeyPassphrase::Keychain { account }
                }),
            },
            SavedCredential::SshAgent => Credential::Agent { socket: None },
        };
        ResolvedDestination {
            protocol: self.protocol,
            host: self.host,
            port: self.port,
            username: self.username,
            remote_directory: self.remote_directory,
            passive_mode: self.passive_mode,
            credential,
            pinned_certificate: self.pinned_certificate,
        }
    }
}

pub(crate) fn load(path: &Path) -> Result<Option<QueueFile>, QueueFileError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(QueueFileError::Unreadable {
                path: path.to_owned(),
                source,
            });
        }
    };
    let file: QueueFile = toml::from_str(&text).map_err(|failure| QueueFileError::Corrupt {
        path: path.to_owned(),
        message: failure.to_string(),
    })?;
    match file.version <= FORMAT_VERSION {
        true => Ok(Some(file)),
        false => Err(QueueFileError::FromANewerVersion {
            path: path.to_owned(),
            found: file.version,
        }),
    }
}

pub(crate) fn save(path: &Path, file: &QueueFile) -> Result<(), QueueFileError> {
    let text = toml::to_string(file).map_err(|failure| QueueFileError::Unencodable {
        message: failure.to_string(),
    })?;
    config_files::replace_file(path, &text).map_err(|source| QueueFileError::Unwritable {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_files;
    use crate::send::{PlannedFile, save_planned_file};

    fn a_saved_job(phase: SavedPhase) -> SavedJob {
        let planned = PlannedFile {
            source: PathBuf::from("/photos/a.NEF"),
            metadata_source: None,
            content: crate::send::Content::Original,
            remote_file_name: "a.NEF".into(),
        };
        SavedJob {
            photo: PathBuf::from("/photos/a.NEF"),
            planned: save_planned_file(&planned),
            destination_name: "agency".into(),
            preset_id: Some("agency-id".into()),
            destination: SavedDestination {
                protocol: Protocol::Ftp,
                host: "ftp.example".into(),
                port: 21,
                username: "photographer".into(),
                remote_directory: "/incoming".into(),
                passive_mode: true,
                credential: SavedCredential::Keychain {
                    account: "agency-id".into(),
                },
                pinned_certificate: None,
            },
            if_exists: IfExists::Skip,
            log_folder: None,
            copy_folder: Some(PathBuf::from("/photos/sent")),
            local_path: PathBuf::from("/photos/a.NEF"),
            is_temporary: false,
            phase,
            failure: (phase == SavedPhase::Failed).then(|| "login refused".to_owned()),
            attempts: 3,
            has_sent_bytes: false,
            moving: false,
        }
    }

    #[test]
    fn a_saved_queue_reads_back_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        let file = QueueFile::new(
            vec![
                a_saved_job(SavedPhase::Queued),
                a_saved_job(SavedPhase::Failed),
            ],
            vec![SentRecord {
                destination: "agency".into(),
                photo: PathBuf::from("/photos/b.NEF"),
            }],
        );

        save(&path, &file).unwrap();

        assert_eq!(load(&path).unwrap(), Some(file));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_save_names_the_queue_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        std::fs::create_dir(&path).unwrap();

        let failure = save(&path, &QueueFile::new(Vec::new(), Vec::new()));

        assert!(
            matches!(&failure, Err(QueueFileError::Unwritable { path: named, .. }) if *named == path),
            "{failure:?}"
        );
    }

    #[cfg(unix)]
    fn a_path_that_is_not_utf8(name: &[u8]) -> PathBuf {
        use std::os::unix::ffi::OsStringExt;

        PathBuf::from(std::ffi::OsString::from_vec([b"/photos/", name].concat()))
    }

    #[cfg(unix)]
    #[test]
    fn a_queue_with_photos_that_are_not_utf8_reads_back_with_the_same_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        let awkward = a_path_that_is_not_utf8(b"caf\xe9/\xffa.NEF");
        let mut job = a_saved_job(SavedPhase::Retrying);
        job.photo = awkward.clone();
        job.local_path = awkward.clone();
        job.copy_folder = Some(awkward.clone());
        job.log_folder = Some(awkward.clone());
        let file = QueueFile::new(
            vec![job],
            vec![SentRecord {
                destination: "agency".into(),
                photo: awkward,
            }],
        );

        save(&path, &file).unwrap();

        assert_eq!(load(&path).unwrap(), Some(file));
    }

    #[test]
    fn a_queue_with_an_enormous_size_limit_still_saves() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        let options = crate::send::SendOptions {
            size_limit_megabytes: Some(1e30),
            ..crate::send::SendOptions::default()
        };
        let planned = PlannedFile {
            source: PathBuf::from("/photos/a.NEF"),
            metadata_source: None,
            content: crate::send::Content::Rendered {
                spec: crate::send::RenderSpec {
                    quality: 85,
                    size_limit_bytes: options.size_limit_bytes(),
                    crop: None,
                    long_edge: None,
                    convert_to_srgb: false,
                    watermark: None,
                    orientation: photorig_core::Orientation::default(),
                },
                template: None,
            },
            remote_file_name: "a.jpg".into(),
        };
        let mut job = a_saved_job(SavedPhase::Queued);
        job.planned = save_planned_file(&planned);
        let file = QueueFile::new(vec![job], Vec::new());

        save(&path, &file).unwrap();

        assert_eq!(load(&path).unwrap(), Some(file));
    }

    #[test]
    fn a_saved_queue_holds_no_password() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");

        save(
            &path,
            &QueueFile::new(vec![a_saved_job(SavedPhase::Queued)], Vec::new()),
        )
        .unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("account = \"agency-id\""), "{text}");
        assert!(!text.to_lowercase().contains("password"), "{text}");
    }

    #[test]
    fn a_destination_with_a_typed_password_is_not_saved() {
        let destination = ResolvedDestination {
            protocol: Protocol::Ftp,
            host: "h".into(),
            port: 21,
            username: "u".into(),
            remote_directory: String::new(),
            passive_mode: true,
            credential: Credential::Password("typed".into()),
            pinned_certificate: None,
        };

        assert_eq!(SavedDestination::of(&destination), None);
    }

    #[test]
    fn a_key_file_or_agent_sign_in_comes_back_from_the_queue_file_without_a_passphrase() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        let signing_in_with = |credential| ResolvedDestination {
            credential,
            ..a_saved_job(SavedPhase::Queued).destination.resolve()
        };
        let key_file = |passphrase| Credential::KeyFile {
            path: PathBuf::from("/keys/agency"),
            passphrase,
        };
        let kept = KeyPassphrase::Keychain {
            account: "agency-id".into(),
        };

        for credential in [
            key_file(kept),
            key_file(KeyPassphrase::NotGiven),
            Credential::Agent { socket: None },
        ] {
            let destination = signing_in_with(credential);
            let job = SavedJob {
                destination: SavedDestination::of(&destination).unwrap(),
                ..a_saved_job(SavedPhase::Queued)
            };
            save(&path, &QueueFile::new(vec![job], Vec::new())).unwrap();

            let mut loaded = load(&path).unwrap().unwrap();

            assert_eq!(loaded.jobs.remove(0).destination.resolve(), destination);
        }
        let typed = signing_in_with(key_file(KeyPassphrase::Typed("secret".into())));
        assert_eq!(SavedDestination::of(&typed), None);
    }

    #[test]
    fn a_missing_file_is_an_empty_queue_and_a_broken_one_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        assert_eq!(load(&path).unwrap(), None);

        std::fs::write(&path, "job = [ this is not toml").unwrap();

        assert!(matches!(load(&path), Err(QueueFileError::Corrupt { .. })));
    }

    #[test]
    fn a_queue_from_a_newer_format_is_not_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        std::fs::write(&path, "version = 99\n").unwrap();

        assert!(matches!(
            load(&path),
            Err(QueueFileError::FromANewerVersion { found: 99, .. })
        ));
    }

    #[test]
    fn a_broken_file_is_kept_beside_the_queue_with_a_bad_suffix() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        std::fs::write(&path, "garbage").unwrap();

        let bad = config_files::set_aside_as_bad(&path).unwrap();

        assert_eq!(bad, folder.path().join("upload-queue.toml.bad"));
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(bad).unwrap(), "garbage");
    }

    #[test]
    fn a_later_broken_file_does_not_overwrite_the_one_kept_before() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-queue.toml");
        std::fs::write(&path, "first").unwrap();
        let first = config_files::set_aside_as_bad(&path).unwrap();
        std::fs::write(&path, "second").unwrap();

        config_files::set_aside_as_bad(&path).unwrap();

        assert_eq!(std::fs::read_to_string(first).unwrap(), "first");
    }
}
