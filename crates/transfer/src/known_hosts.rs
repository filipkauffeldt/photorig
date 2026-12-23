use std::fmt;
use std::sync::Arc;

use russh::keys::ssh_key::known_hosts::{Entry, HostPatterns, KnownHosts as ParsedKnownHosts};
use russh::keys::ssh_key::{HashAlg, PublicKey};

use crate::{Result, TransferError};

const STANDARD_SSH_PORT: u16 = 22;

type ReadKnownHosts = dyn Fn() -> std::result::Result<String, String> + Send + Sync;

/// The host keys the caller trusts, as lines in OpenSSH's known_hosts form. They are read at every
/// connection, and a connection is refused when they cannot be.
#[derive(Clone)]
pub struct TrustedHostKeys(Arc<ReadKnownHosts>);

impl TrustedHostKeys {
    pub fn read_with(
        read: impl Fn() -> std::result::Result<String, String> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(read))
    }

    pub fn fingerprint_for(&self, host: &str, port: u16) -> Result<Option<String>> {
        Ok(self.keys_for(host, port)?.first().map(fingerprint_of))
    }

    pub(crate) fn keys_for(&self, host: &str, port: u16) -> Result<Vec<PublicKey>> {
        let known_hosts =
            (self.0)().map_err(|message| TransferError::KnownHostsUnreadable { message })?;
        remembered_keys(&known_hosts, host, port)
    }
}

impl fmt::Debug for TrustedHostKeys {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TrustedHostKeys")
    }
}

pub fn host_entry_name(host: &str, port: u16) -> String {
    if port == STANDARD_SSH_PORT {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

pub fn fingerprint_of(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

pub fn remembered_keys(known_hosts: &str, host: &str, port: u16) -> Result<Vec<PublicKey>> {
    let mut keys = Vec::new();
    for parsed in ParsedKnownHosts::new(known_hosts) {
        let entry = parsed.map_err(invalid_entry)?;
        if entry_matches_host(&entry, host, port) {
            keys.push(entry.public_key().clone());
        }
    }
    Ok(keys)
}

pub fn check_every_line(known_hosts: &str) -> Result<()> {
    remembered_keys(known_hosts, "", STANDARD_SSH_PORT).map(drop)
}

/// The line to store so that the presented key is trusted for the host, or none if it already is.
/// When one is returned, the lines that name the host make way for it. Another remembered key is
/// only replaced when `replaced_fingerprint` says it is the one the user was shown.
pub fn line_to_remember(
    known_hosts: &str,
    host: &str,
    port: u16,
    presented_key_in_openssh_form: &str,
    replaced_fingerprint: Option<&str>,
) -> Result<Option<String>> {
    let key = PublicKey::from_openssh(presented_key_in_openssh_form).map_err(invalid_entry)?;
    let remembered = remembered_keys(known_hosts, host, port)?;
    let replaces_the_shown_key = remembered.iter().any(|remembered_key| {
        Some(fingerprint_of(remembered_key).as_str()) == replaced_fingerprint
    });
    if !replaces_the_shown_key {
        if holds_exactly(&remembered, &key) {
            return Ok(None);
        }
        if let Some(other_key) = remembered.first() {
            return Err(TransferError::OtherHostKeyRemembered {
                host: host.to_owned(),
                remembered_fingerprint: fingerprint_of(other_key),
                presented_fingerprint: fingerprint_of(&key),
            });
        }
    }
    let key_line = key.to_openssh().map_err(invalid_entry)?;
    Ok(Some(format!("{} {key_line}", host_entry_name(host, port))))
}

pub fn line_names_host(line: &str, host: &str, port: u16) -> bool {
    line.trim()
        .parse::<Entry>()
        .is_ok_and(|entry| entry_matches_host(&entry, host, port))
}

fn holds_exactly(remembered: &[PublicKey], key: &PublicKey) -> bool {
    remembered
        .iter()
        .any(|remembered_key| remembered_key.key_data() == key.key_data())
}

fn invalid_entry(failure: russh::keys::ssh_key::Error) -> TransferError {
    TransferError::KnownHostsInvalid {
        message: failure.to_string(),
    }
}

fn entry_matches_host(entry: &Entry, host: &str, port: u16) -> bool {
    let HostPatterns::Patterns(patterns) = entry.host_patterns() else {
        return false;
    };
    entry.marker().is_none() && host_patterns_match(patterns, host, port)
}

fn host_patterns_match(patterns: &[String], host: &str, port: u16) -> bool {
    let mut matched = false;
    for pattern in patterns {
        if let Some(negated) = pattern.strip_prefix('!') {
            if host_pattern_matches(negated, host, port) {
                return false;
            }
        } else if host_pattern_matches(pattern, host, port) {
            matched = true;
        }
    }
    matched
}

fn host_pattern_matches(pattern: &str, host: &str, port: u16) -> bool {
    if let Some(bracketed) = pattern.strip_prefix('[') {
        let Some((pattern_host, bracketed_port)) = bracketed.split_once(']') else {
            return false;
        };
        let Some(pattern_port) = bracketed_port.strip_prefix(':') else {
            return false;
        };
        let Ok(pattern_port) = pattern_port.parse::<u16>() else {
            return false;
        };
        return glob_matches(pattern_host.as_bytes(), host.as_bytes()) && pattern_port == port;
    }
    glob_matches(pattern.as_bytes(), host.as_bytes()) && port == STANDARD_SSH_PORT
}

fn glob_matches(pattern: &[u8], text: &[u8]) -> bool {
    let mut pattern_index = 0;
    let mut text_index = 0;
    let mut star: Option<(usize, usize)> = None;
    while text_index < text.len() {
        if pattern_index < pattern.len() && pattern[pattern_index] == b'*' {
            star = Some((pattern_index, text_index));
            pattern_index += 1;
        } else if pattern_index < pattern.len()
            && (pattern[pattern_index] == b'?' || pattern[pattern_index] == text[text_index])
        {
            pattern_index += 1;
            text_index += 1;
        } else if let Some((star_pattern_index, star_text_index)) = star {
            pattern_index = star_pattern_index + 1;
            text_index = star_text_index + 1;
            star = Some((star_pattern_index, text_index));
        } else {
            return false;
        }
    }
    pattern[pattern_index..]
        .iter()
        .all(|pattern_byte| *pattern_byte == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::ssh_key::public::{Ed25519PublicKey, KeyData};

    fn test_key(seed: u8) -> PublicKey {
        PublicKey::new(
            KeyData::Ed25519(Ed25519PublicKey([
                seed, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
                23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
            ])),
            "test key",
        )
    }

    fn line_for(pattern: &str, seed: u8) -> String {
        format!("{pattern} {}", test_key(seed).to_openssh().unwrap())
    }

    fn remember(known_hosts: &str, port: u16, seed: u8) -> Result<Option<String>> {
        let key = test_key(seed).to_openssh().unwrap();
        line_to_remember(known_hosts, "shoot.example", port, &key, None)
    }

    #[test]
    fn host_entry_names_use_the_bare_host_for_the_standard_port() {
        assert_eq!(host_entry_name("shoot.example", 22), "shoot.example");
        assert_eq!(
            host_entry_name("shoot.example", 2222),
            "[shoot.example]:2222"
        );
    }

    #[test]
    fn a_first_use_key_is_remembered_in_openssh_form_for_its_port() {
        let stored = line_for("shoot.example", 1);

        let line = remember(&stored, 2222, 2).unwrap();

        assert_eq!(line, Some(line_for("[shoot.example]:2222", 2)));
    }

    #[test]
    fn a_key_already_remembered_needs_no_line_whatever_its_comment() {
        let recommented = PublicKey::new(test_key(1).key_data().clone(), "another comment");
        let stored = format!("shoot.example {}", recommented.to_openssh().unwrap());

        assert_eq!(remember(&stored, 22, 1).unwrap(), None);
    }

    #[test]
    fn a_key_other_than_the_remembered_one_is_refused_even_under_a_wildcard() {
        for pattern in ["shoot.example", "*.example"] {
            let failure = remember(&line_for(pattern, 1), 22, 2).unwrap_err();

            assert!(
                matches!(failure, TransferError::OtherHostKeyRemembered { .. }),
                "{pattern}: {failure:?}"
            );
        }
    }

    #[test]
    fn a_key_replaces_only_the_one_the_user_was_shown() {
        let presented = test_key(2).to_openssh().unwrap();
        let shown = fingerprint_of(&test_key(1));
        let replace =
            |stored: &str| line_to_remember(stored, "shoot.example", 22, &presented, Some(&shown));

        assert!(replace(&line_for("shoot.example", 1)).unwrap().is_some());
        assert!(matches!(
            replace(&line_for("shoot.example", 3)),
            Err(TransferError::OtherHostKeyRemembered { .. })
        ));
    }

    #[test]
    fn a_remembered_key_matches_only_its_host_and_port() {
        let stored = line_for("shoot.example", 1);

        assert_eq!(
            remembered_keys(&stored, "shoot.example", 22).unwrap(),
            [test_key(1)]
        );
        for (host, port) in [
            ("shoot.example", 2222),
            ("other.example", 22),
            ("SHOOT.example", 22),
            ("sub.shoot.example", 22),
        ] {
            let keys = remembered_keys(&stored, host, port).unwrap();
            assert!(keys.is_empty(), "{host}:{port}");
        }
    }

    #[test]
    fn glob_and_negation_patterns_match_openssh_style() {
        let stored = format!(
            "{}\n{}",
            line_for("*.example,!private.example", 1),
            line_for("!*.example,*.org", 2),
        );
        let keys_for = |host| remembered_keys(&stored, host, 22).unwrap();

        assert_eq!(keys_for("shoot.example"), [test_key(1)]);
        assert!(keys_for("private.example").is_empty());
        assert_eq!(keys_for("shoot.org"), [test_key(2)]);
    }

    #[test]
    fn a_bracketed_pattern_matches_only_its_port() {
        let stored = line_for("[127.0.0.*]:2200", 1);

        assert_eq!(
            remembered_keys(&stored, "127.0.0.1", 2200).unwrap(),
            [test_key(1)]
        );
        assert!(
            remembered_keys(&stored, "127.0.0.1", 22)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn glob_matching_covers_stars_and_single_characters() {
        assert!(glob_matches(b"*.example", b"shoot.example"));
        assert!(glob_matches(b"shoot.*", b"shoot.example"));
        assert!(glob_matches(b"?????.example", b"shoot.example"));
        assert!(glob_matches(b"*", b"anything"));
        assert!(glob_matches(b"a*b*c", b"a123b456c"));
        assert!(!glob_matches(b"*.example", b"shoot.example.org"));
        assert!(!glob_matches(b"shoot.example", b"Shoot.example"));
        assert!(!glob_matches(b"a*b*c", b"a123b456"));
    }

    #[test]
    fn a_malformed_line_is_an_error_rather_than_a_silent_skip() {
        let failure = check_every_line("shoot.example this-is-not-a-key").unwrap_err();

        assert!(matches!(failure, TransferError::KnownHostsInvalid { .. }));
    }

    #[test]
    fn fingerprints_use_the_openssh_sha256_form() {
        assert!(fingerprint_of(&test_key(1)).starts_with("SHA256:"));
    }
}
