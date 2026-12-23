use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::destination::split_host_and_port;
use crate::{Credential, KeyPassphrase, ResolvedDestination, Result, TransferError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Ftp,
    Ftps,
    Sftp,
}

impl Protocol {
    pub fn default_port(self) -> u16 {
        match self {
            Self::Ftp | Self::Ftps => 21,
            Self::Sftp => 22,
        }
    }

    pub fn from_scheme(scheme: &str) -> Option<Self> {
        match scheme {
            "ftp" => Some(Self::Ftp),
            "ftps" => Some(Self::Ftps),
            "sftp" => Some(Self::Sftp),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum AuthMethod {
    #[default]
    Password,
    KeyFile {
        path: String,
    },
    SshAgent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct DestinationPreset {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    pub user: String,
    #[serde(default)]
    pub remote_directory: String,
    #[serde(default = "passive_mode_by_default")]
    pub passive_mode: bool,
    #[serde(default)]
    pub auth: AuthMethod,
    #[serde(default)]
    pub pinned_certificate: Option<String>,
    #[serde(default)]
    pub auto_send_tagged: bool,
    #[serde(default)]
    pub include_xmp_sidecar: bool,
    #[serde(default)]
    pub default_destination: bool,
}

impl DestinationPreset {
    pub fn validate(&self) -> Result<()> {
        let typed_host = read_typed_host(&self.host);
        for (field, value) in [
            ("name", self.name.as_str()),
            ("host", typed_host.host.as_str()),
            ("user", self.user_name(&typed_host)),
        ] {
            if value.trim().is_empty() {
                return Err(TransferError::PresetIncomplete {
                    name: self.name.clone(),
                    field,
                });
            }
        }
        if self.protocol != Protocol::Sftp && self.auth != AuthMethod::Password {
            return Err(TransferError::PresetAuthUnsupported {
                name: self.name.clone(),
            });
        }
        if matches!(&self.auth, AuthMethod::KeyFile { path } if path.trim().is_empty()) {
            return Err(TransferError::PresetIncomplete {
                name: self.name.clone(),
                field: "key file",
            });
        }
        if let Some(fingerprint) = &self.pinned_certificate
            && !is_sha256_fingerprint(fingerprint)
        {
            return Err(TransferError::PinnedCertificateInvalid {
                name: self.name.clone(),
                fingerprint: fingerprint.clone(),
            });
        }
        Ok(())
    }

    /// The preset as it may be stored: a password pasted into the host field is left out.
    pub fn without_a_pasted_password(&self) -> Self {
        Self {
            host: without_the_password(&self.host),
            ..self.clone()
        }
    }

    fn user_name<'a>(&'a self, typed_host: &'a TypedHost) -> &'a str {
        match self.user.trim().is_empty() {
            true => &typed_host.user,
            false => &self.user,
        }
    }

    pub fn keychain_account(&self) -> &str {
        match self.id.is_empty() {
            true => &self.name,
            false => &self.id,
        }
    }

    pub fn resolve(&self) -> Result<ResolvedDestination> {
        self.validate()?;
        let typed_host = read_typed_host(&self.host);
        let credential = match &self.auth {
            AuthMethod::Password => Credential::Keychain {
                account: self.keychain_account().to_owned(),
            },
            AuthMethod::KeyFile { path } => Credential::KeyFile {
                path: expand_home_directory(path),
                passphrase: KeyPassphrase::Keychain {
                    account: self.keychain_account().to_owned(),
                },
            },
            AuthMethod::SshAgent => Credential::Agent { socket: None },
        };
        Ok(ResolvedDestination {
            protocol: self.protocol,
            port: self
                .port
                .or(typed_host.port)
                .unwrap_or_else(|| self.protocol.default_port()),
            username: self.user_name(&typed_host).to_owned(),
            host: typed_host.host,
            remote_directory: self.remote_directory.clone(),
            passive_mode: self.passive_mode,
            credential,
            pinned_certificate: self.pinned_certificate.clone(),
        })
    }
}

struct TypedHost {
    host: String,
    user: String,
    port: Option<u16>,
}

fn read_typed_host(typed: &str) -> TypedHost {
    let trimmed = typed.trim();
    let without_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let authority = without_scheme.split('/').next().unwrap_or(without_scheme);
    let (user_info, host_and_port) = authority.rsplit_once('@').unwrap_or(("", authority));
    let (host, port) = split_host_and_port(host_and_port);
    TypedHost {
        host: host.to_owned(),
        user: user_info.split(':').next().unwrap_or_default().to_owned(),
        port: port.and_then(|digits| digits.parse().ok()),
    }
}

fn without_the_password(typed: &str) -> String {
    let authority_start = typed
        .find("://")
        .map_or(0, |scheme_end| scheme_end + "://".len());
    let authority = typed[authority_start..]
        .split('/')
        .next()
        .unwrap_or_default();
    let Some((user_info, _)) = authority.rsplit_once('@') else {
        return typed.to_owned();
    };
    let Some((user, _)) = user_info.split_once(':') else {
        return typed.to_owned();
    };
    let after_the_user_info = &typed[authority_start + user_info.len()..];
    format!("{}{user}{after_the_user_info}", &typed[..authority_start])
}

pub fn fresh_preset_id() -> String {
    let nanoseconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let salt = RandomState::new().build_hasher().finish();
    format!("{nanoseconds:x}{salt:016x}")
}

pub fn is_sha256_fingerprint(fingerprint: &str) -> bool {
    fingerprint.len() == 64 && fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn passive_mode_by_default() -> bool {
    true
}

fn expand_home_directory(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => match dirs::home_dir() {
            Some(home) => home.join(rest),
            None => PathBuf::from(path),
        },
        None => PathBuf::from(path),
    }
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
pub struct PresetFile {
    #[serde(rename = "preset", default)]
    pub presets: Vec<DestinationPreset>,
}

impl PresetFile {
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).map_err(|failure| TransferError::PresetFileInvalid {
            path: String::new(),
            message: failure.to_string(),
        })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(failure) if failure.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(failure) => {
                return Err(TransferError::PresetFileUnreadable {
                    path: path.display().to_string(),
                    message: failure.to_string(),
                });
            }
        };
        Self::from_toml(&text).map_err(|failure| match failure {
            TransferError::PresetFileInvalid { message, .. } => TransferError::PresetFileInvalid {
                path: path.display().to_string(),
                message,
            },
            other => other,
        })
    }

    pub fn find(&self, name: &str) -> Option<&DestinationPreset> {
        self.presets.iter().find(|preset| preset.name == name)
    }

    pub fn upsert(&mut self, preset: DestinationPreset) {
        self.presets
            .retain(|existing| existing.id != preset.id && existing.name != preset.name);
        self.presets.push(preset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire_preset() -> DestinationPreset {
        DestinationPreset {
            id: "acme-id".into(),
            name: "acme-ftp".into(),
            protocol: Protocol::Ftp,
            host: "ftp.acme.example".into(),
            port: None,
            user: "photographer".into(),
            remote_directory: "/incoming/{date}".into(),
            passive_mode: true,
            auth: AuthMethod::Password,
            pinned_certificate: None,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
        }
    }

    #[test]
    fn reads_kebab_case_fields_and_lowercase_protocols() {
        let text = r#"
            [[preset]]
            id = "acme-id"
            name = "acme-ftp"
            protocol = "ftp"
            host = "ftp.acme.example"
            user = "photographer"
            remote-directory = "/incoming/{date}"
        "#;

        assert_eq!(
            PresetFile::from_toml(text).unwrap().presets,
            [wire_preset()]
        );
    }

    #[test]
    fn loading_a_missing_file_gives_an_empty_file() {
        let loaded = PresetFile::load(Path::new("/nonexistent/upload-presets.toml")).unwrap();
        assert_eq!(loaded, PresetFile::default());
    }

    #[test]
    fn an_invalid_presets_file_reports_its_path() {
        let failure = PresetFile::from_toml("preset = 17").unwrap_err();
        assert!(matches!(failure, TransferError::PresetFileInvalid { .. }));
    }

    #[test]
    fn resolving_a_password_preset_reads_the_keychain_under_its_id_not_its_name() {
        let renamed = DestinationPreset {
            name: "renamed".into(),
            ..wire_preset()
        };

        let destination = renamed.resolve().unwrap();

        assert_eq!(destination.port, 21);
        assert_eq!(
            destination.credential,
            Credential::Keychain {
                account: "acme-id".into()
            }
        );
    }

    #[test]
    fn saving_a_renamed_preset_replaces_the_one_with_the_same_id() {
        let mut file = PresetFile {
            presets: vec![wire_preset()],
        };

        file.upsert(DestinationPreset {
            name: "renamed".into(),
            ..wire_preset()
        });

        let names: Vec<&str> = file
            .presets
            .iter()
            .map(|preset| preset.name.as_str())
            .collect();
        assert_eq!(names, ["renamed"]);
    }

    #[test]
    fn fresh_ids_differ() {
        assert_ne!(fresh_preset_id(), fresh_preset_id());
    }

    #[test]
    fn a_host_typed_with_a_scheme_a_path_or_spaces_resolves_to_the_bare_host_name() {
        for typed in [
            "u472918-sub1.your-storagebox.de/",
            " u472918-sub1.your-storagebox.de ",
            "sftp://u472918-sub1.your-storagebox.de/incoming",
            "u472918-sub1.your-storagebox.de",
        ] {
            let preset = DestinationPreset {
                host: typed.into(),
                ..wire_preset()
            };

            let destination = preset.resolve().unwrap();

            assert_eq!(
                destination.host, "u472918-sub1.your-storagebox.de",
                "{typed:?}"
            );
        }
    }

    fn resolved_with(host: &str, user: &str, port: Option<u16>) -> ResolvedDestination {
        DestinationPreset {
            host: host.into(),
            user: user.into(),
            port,
            ..wire_preset()
        }
        .resolve()
        .unwrap()
    }

    #[test]
    fn a_pasted_user_name_is_dropped_from_the_host_and_used_when_the_user_field_is_empty() {
        let destination = resolved_with("sftp://photographer@ftp.example.com/incoming", "", None);

        assert_eq!(destination.host, "ftp.example.com");
        assert_eq!(destination.username, "photographer");
    }

    #[test]
    fn a_pasted_port_is_dropped_from_the_host_and_used_when_the_port_field_is_empty() {
        let destination = resolved_with("ftp.example.com:2222", "photographer", None);

        assert_eq!(destination.host, "ftp.example.com");
        assert_eq!(destination.port, 2222);
    }

    #[test]
    fn a_pasted_user_and_port_both_come_out_of_a_full_address() {
        let destination = resolved_with(
            "sftp://photographer@ftp.example.com:2222/incoming",
            "",
            None,
        );

        assert_eq!(destination.host, "ftp.example.com");
        assert_eq!(destination.username, "photographer");
        assert_eq!(destination.port, 2222);
    }

    #[test]
    fn a_pasted_password_is_never_kept_in_the_host_or_the_user() {
        let destination = resolved_with("sftp://photographer:secret@ftp.example.com", "", None);

        assert_eq!(destination.host, "ftp.example.com");
        assert_eq!(destination.username, "photographer");
    }

    #[test]
    fn the_user_and_port_fields_win_over_the_ones_pasted_into_the_host() {
        let destination = resolved_with(
            "sftp://pasted@ftp.example.com:2222/incoming",
            "typed",
            Some(2200),
        );

        assert_eq!(destination.host, "ftp.example.com");
        assert_eq!(destination.username, "typed");
        assert_eq!(destination.port, 2200);
    }

    #[test]
    fn a_bracketed_ipv6_address_loses_its_brackets_and_keeps_its_port() {
        let destination = resolved_with("[::1]:2222", "photographer", None);

        assert_eq!(destination.host, "::1");
        assert_eq!(destination.port, 2222);
    }

    #[test]
    fn an_ipv6_address_typed_without_brackets_is_left_whole() {
        for typed in ["::1", "2001:db8::2", "[2001:db8::2]"] {
            let destination = resolved_with(typed, "photographer", None);

            assert_eq!(
                destination.host,
                typed.trim_matches(['[', ']']),
                "{typed:?}"
            );
            assert_eq!(destination.port, 21, "{typed:?}");
        }
    }

    #[test]
    fn a_plain_host_resolves_unchanged_with_the_users_fields() {
        let destination = resolved_with("ftp.example.com", "photographer", Some(2121));

        assert_eq!(destination.host, "ftp.example.com");
        assert_eq!(destination.username, "photographer");
        assert_eq!(destination.port, 2121);
    }

    #[test]
    fn a_user_pasted_in_the_host_satisfies_the_required_user() {
        DestinationPreset {
            host: "sftp://photographer@ftp.example.com".into(),
            user: String::new(),
            ..wire_preset()
        }
        .validate()
        .unwrap();
    }

    #[test]
    fn a_host_that_is_only_a_scheme_or_a_user_is_reported_as_missing() {
        for typed in ["sftp://", "photographer@", "sftp:///incoming"] {
            let failure = DestinationPreset {
                host: typed.into(),
                ..wire_preset()
            }
            .validate()
            .unwrap_err();

            assert!(
                matches!(
                    failure,
                    TransferError::PresetIncomplete { field: "host", .. }
                ),
                "{typed:?}"
            );
        }
    }

    #[test]
    fn a_key_file_preset_resolves_to_an_sftp_key_credential() {
        let preset = DestinationPreset {
            id: "newsroom-id".into(),
            name: "newsroom".into(),
            protocol: Protocol::Sftp,
            host: "sftp.newsroom.example".into(),
            port: Some(2222),
            user: "photographer".into(),
            remote_directory: "/incoming".into(),
            passive_mode: true,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
            auth: AuthMethod::KeyFile {
                path: "/home/photographer/keys/id_ed25519".into(),
            },
            pinned_certificate: None,
        };
        let destination = preset.resolve().unwrap();
        assert_eq!(destination.port, 2222);
        assert_eq!(
            destination.credential,
            Credential::KeyFile {
                path: PathBuf::from("/home/photographer/keys/id_ed25519"),
                passphrase: KeyPassphrase::Keychain {
                    account: "newsroom-id".into()
                },
            }
        );
    }

    #[test]
    fn a_key_file_is_rejected_for_ftp_presets() {
        let failure = DestinationPreset {
            id: "bad-id".into(),
            name: "bad".into(),
            protocol: Protocol::Ftp,
            host: "ftp.example".into(),
            port: None,
            user: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
            auth: AuthMethod::KeyFile {
                path: "~/.ssh/id_ed25519".into(),
            },
            pinned_certificate: None,
        }
        .validate()
        .unwrap_err();
        assert!(matches!(
            failure,
            TransferError::PresetAuthUnsupported { .. }
        ));
    }

    #[test]
    fn the_ssh_agent_sign_in_round_trips_and_is_only_for_sftp() {
        let preset = DestinationPreset {
            protocol: Protocol::Sftp,
            auth: AuthMethod::SshAgent,
            ..wire_preset()
        };
        let text = toml::to_string(&preset).unwrap();

        assert!(text.contains("type = \"ssh-agent\""));
        assert_eq!(toml::from_str::<DestinationPreset>(&text).unwrap(), preset);
        assert_eq!(
            preset.resolve().unwrap().credential,
            Credential::Agent { socket: None }
        );
        let over_ftp = DestinationPreset {
            protocol: Protocol::Ftp,
            ..preset
        };
        assert!(matches!(
            over_ftp.validate(),
            Err(TransferError::PresetAuthUnsupported { .. })
        ));
    }

    #[test]
    fn a_key_file_sign_in_without_a_key_file_is_incomplete() {
        let preset = DestinationPreset {
            protocol: Protocol::Sftp,
            auth: AuthMethod::KeyFile { path: " ".into() },
            ..wire_preset()
        };

        assert!(matches!(
            preset.validate(),
            Err(TransferError::PresetIncomplete {
                field: "key file",
                ..
            })
        ));
    }

    #[test]
    fn an_incomplete_preset_names_the_missing_field() {
        let failure = DestinationPreset {
            host: String::new(),
            ..wire_preset()
        }
        .validate()
        .unwrap_err();
        assert!(matches!(
            failure,
            TransferError::PresetIncomplete { field: "host", .. }
        ));
    }

    #[test]
    fn a_home_relative_key_path_expands_to_the_user_home() {
        let preset = DestinationPreset {
            id: "newsroom-id".into(),
            name: "newsroom".into(),
            protocol: Protocol::Sftp,
            host: "sftp.newsroom.example".into(),
            port: None,
            user: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
            auth: AuthMethod::KeyFile {
                path: "~/.ssh/id_ed25519".into(),
            },
            pinned_certificate: None,
        };
        let credential = preset.resolve().unwrap().credential;
        match (credential, dirs::home_dir()) {
            (Credential::KeyFile { path, .. }, Some(home)) => {
                assert_eq!(path, home.join(".ssh/id_ed25519"));
            }
            (Credential::KeyFile { path, .. }, None) => {
                assert_eq!(path, PathBuf::from("~/.ssh/id_ed25519"));
            }
            other => panic!("expected a key file credential, got {other:?}"),
        }
    }

    const SAMPLE_FINGERPRINT: &str =
        "a3f5c3e0d6c9f7b1e4a2d8c6b0a9d7e5f3c1b8a6d4c2e0f8a6b4d2c0e8f6a4b2";

    #[test]
    fn an_invalid_pinned_fingerprint_is_rejected() {
        for fingerprint in ["", "a3f5", "z".repeat(64).as_str()] {
            let failure = DestinationPreset {
                pinned_certificate: Some(fingerprint.into()),
                ..wire_preset()
            }
            .validate()
            .unwrap_err();
            assert!(
                matches!(failure, TransferError::PinnedCertificateInvalid { .. }),
                "expected {fingerprint:?} to be rejected"
            );
        }
    }

    #[test]
    fn a_valid_fingerprint_passes_validation() {
        DestinationPreset {
            pinned_certificate: Some(SAMPLE_FINGERPRINT.to_ascii_uppercase()),
            ..wire_preset()
        }
        .validate()
        .unwrap();
    }
}
