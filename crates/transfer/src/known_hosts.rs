use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use photorig_core::file_replacement::replace_file;
use russh::keys::ssh_key::known_hosts::{Entry, HostPatterns, KnownHosts as ParsedKnownHosts};
use russh::keys::ssh_key::{HashAlg, PublicKey};

use crate::{Result, TransferError};

const STANDARD_SSH_PORT: u16 = 22;

pub fn path_in_config_directory() -> Option<PathBuf> {
    dirs::config_dir().map(|config_directory| config_directory.join("photorig").join("known_hosts"))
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

pub fn remembered_keys(store: &Path, host: &str, port: u16) -> Result<Vec<PublicKey>> {
    let text = read_store_or_empty(store)?;
    keys_remembered_in(&text, store, host, port)
}

fn keys_remembered_in(text: &str, store: &Path, host: &str, port: u16) -> Result<Vec<PublicKey>> {
    let mut keys = Vec::new();
    for parsed in ParsedKnownHosts::new(text) {
        let entry = parsed.map_err(|failure| invalid_store(store, failure))?;
        if entry_matches_host(&entry, host, port) {
            keys.push(entry.public_key().clone());
        }
    }
    Ok(keys)
}

pub fn remember_host_key(store: &Path, host: &str, port: u16, key: &PublicKey) -> Result<()> {
    let _write_lock = lock_store_writes(store)?;
    let text = read_store_or_empty(store)?;
    let remembered = keys_remembered_in(&text, store, host, port)?;
    match remembered.first() {
        None => write_store_atomically(
            store,
            &with_host_key_appended(store, &text, host, port, key)?,
        ),
        Some(_) if holds_exactly(&remembered, key) => Ok(()),
        Some(other_key) => Err(TransferError::OtherHostKeyRemembered {
            host: host.to_owned(),
            remembered_fingerprint: fingerprint_of(other_key),
            presented_fingerprint: fingerprint_of(key),
        }),
    }
}

fn holds_exactly(remembered: &[PublicKey], key: &PublicKey) -> bool {
    remembered
        .iter()
        .any(|remembered_key| remembered_key.key_data() == key.key_data())
}

pub fn trusted_fingerprint(store: Option<&Path>, host: &str, port: u16) -> Result<Option<String>> {
    let store = store_or_default(store)?;
    let keys = remembered_keys(&store, host, port)?;
    Ok(keys.first().map(fingerprint_of))
}

pub fn remember_presented_key(
    store: Option<&Path>,
    host: &str,
    port: u16,
    presented_key_in_openssh_form: &str,
) -> Result<()> {
    let store = store_or_default(store)?;
    let key = PublicKey::from_openssh(presented_key_in_openssh_form)
        .map_err(|failure| invalid_store(&store, failure))?;
    remember_host_key(&store, host, port, &key)
}

pub fn trust_presented_key(
    store: Option<&Path>,
    host: &str,
    port: u16,
    presented_key_in_openssh_form: &str,
) -> Result<()> {
    let store = store_or_default(store)?;
    let key = PublicKey::from_openssh(presented_key_in_openssh_form)
        .map_err(|failure| invalid_store(&store, failure))?;
    replace_host_key(&store, host, port, &key)
}

fn store_or_default(store: Option<&Path>) -> Result<PathBuf> {
    store
        .map(Path::to_path_buf)
        .or_else(path_in_config_directory)
        .ok_or(TransferError::KnownHostsStoreUnavailable)
}

pub fn forget_host(store: &Path, host: &str, port: u16) -> Result<bool> {
    let _write_lock = lock_store_writes(store)?;
    let text = read_store_or_empty(store)?;
    let Some(without_host) = without_entries_for(&text, host, port) else {
        return Ok(false);
    };
    write_store_atomically(store, &without_host)?;
    Ok(true)
}

pub fn replace_host_key(store: &Path, host: &str, port: u16, key: &PublicKey) -> Result<()> {
    let _write_lock = lock_store_writes(store)?;
    let text = read_store_or_empty(store)?;
    let without_host = without_entries_for(&text, host, port).unwrap_or(text);
    write_store_atomically(
        store,
        &with_host_key_appended(store, &without_host, host, port, key)?,
    )
}

fn with_host_key_appended(
    store: &Path,
    text: &str,
    host: &str,
    port: u16,
    key: &PublicKey,
) -> Result<String> {
    let key_line = key
        .to_openssh()
        .map_err(|failure| invalid_store(store, failure))?;
    let mut appended = text.to_owned();
    if !appended.is_empty() && !appended.ends_with('\n') {
        appended.push('\n');
    }
    appended.push_str(&format!("{} {}\n", host_entry_name(host, port), key_line));
    Ok(appended)
}

fn without_entries_for(text: &str, host: &str, port: u16) -> Option<String> {
    let mut kept_lines = Vec::new();
    let mut removed_any = false;
    for line in text.lines() {
        let removed = match line.trim().parse::<Entry>() {
            Ok(entry) => entry_matches_host(&entry, host, port),
            Err(_) => false,
        };
        if removed {
            removed_any = true;
        } else {
            kept_lines.push(line);
        }
    }
    if !removed_any {
        return None;
    }
    let mut rewritten = kept_lines.join("\n");
    if !rewritten.is_empty() {
        rewritten.push('\n');
    }
    Some(rewritten)
}

fn write_store_atomically(store: &Path, text: &str) -> Result<()> {
    replace_file(store, text.as_bytes()).map_err(|failure| unwritable(store, failure))
}

fn read_store_or_empty(store: &Path) -> Result<String> {
    match fs::read_to_string(store) {
        Ok(text) => Ok(text),
        Err(failure) if failure.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(failure) => Err(TransferError::KnownHostsUnreadable {
            path: store.display().to_string(),
            message: failure.to_string(),
        }),
    }
}

fn lock_store_writes(store: &Path) -> Result<File> {
    if let Some(parent) = store.parent() {
        fs::create_dir_all(parent).map_err(|failure| unwritable(store, failure))?;
    }
    let lock_path = store.with_added_extension("lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|failure| unwritable(&lock_path, failure))?;
    lock_file
        .lock()
        .map_err(|failure| unwritable(&lock_path, failure))?;
    Ok(lock_file)
}

fn invalid_store(store: &Path, failure: russh::keys::ssh_key::Error) -> TransferError {
    TransferError::KnownHostsInvalid {
        path: store.display().to_string(),
        message: failure.to_string(),
    }
}

fn unwritable(path: &Path, failure: std::io::Error) -> TransferError {
    TransferError::KnownHostsUnwritable {
        path: path.display().to_string(),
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

    fn write_store(text: &str) -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let store = directory.path().join("known_hosts");
        fs::write(&store, text).unwrap();
        (directory, store)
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
    fn the_first_remembered_key_is_recorded_in_openssh_format() {
        let directory = tempfile::tempdir().unwrap();
        let store = directory.path().join("nested").join("known_hosts");
        let key = test_key(1);
        remember_host_key(&store, "shoot.example", 2222, &key).unwrap();
        let text = fs::read_to_string(&store).unwrap();
        let expected_line = format!("[shoot.example]:2222 {}", key.to_openssh().unwrap());
        assert_eq!(text.trim_end(), expected_line);
        assert_eq!(
            remembered_keys(&store, "shoot.example", 2222).unwrap(),
            [key]
        );
    }

    #[test]
    fn remembering_into_an_empty_store_stores_the_key() {
        let (_directory, store) = write_store("");
        let key = test_key(1);

        remember_host_key(&store, "shoot.example", 22, &key).unwrap();

        assert_eq!(remembered_keys(&store, "shoot.example", 22).unwrap(), [key]);
    }

    #[test]
    fn remembering_the_same_key_twice_leaves_one_line() {
        let (_directory, store) = write_store("");
        let key = test_key(1);

        remember_host_key(&store, "shoot.example", 22, &key).unwrap();
        remember_host_key(&store, "shoot.example", 22, &key).unwrap();

        let text = fs::read_to_string(&store).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert_eq!(remembered_keys(&store, "shoot.example", 22).unwrap(), [key]);
    }

    #[test]
    fn remembering_the_same_key_under_another_comment_leaves_one_line() {
        let (_directory, store) = write_store("");
        let key = test_key(1);
        let recommented = PublicKey::new(key.key_data().clone(), "another comment");

        remember_host_key(&store, "shoot.example", 22, &key).unwrap();
        remember_host_key(&store, "shoot.example", 22, &recommented).unwrap();

        assert_eq!(fs::read_to_string(&store).unwrap().lines().count(), 1);
    }

    #[test]
    fn remembering_a_different_key_stores_nothing_and_reports_it() {
        let (_directory, store) = write_store("");
        let stored_key = test_key(1);
        let shown_key = test_key(2);
        remember_host_key(&store, "shoot.example", 22, &stored_key).unwrap();

        let failure = remember_host_key(&store, "shoot.example", 22, &shown_key).unwrap_err();

        let TransferError::OtherHostKeyRemembered {
            remembered_fingerprint,
            presented_fingerprint,
            ..
        } = failure
        else {
            panic!("expected another key to be reported, got {failure:?}");
        };
        assert_eq!(remembered_fingerprint, fingerprint_of(&stored_key));
        assert_eq!(presented_fingerprint, fingerprint_of(&shown_key));
        assert_eq!(
            remembered_keys(&store, "shoot.example", 22).unwrap(),
            [stored_key]
        );
        assert_eq!(fs::read_to_string(&store).unwrap().lines().count(), 1);
    }

    #[test]
    fn remembering_a_key_for_a_host_covered_by_a_wildcard_entry_with_another_key_stores_nothing() {
        let wildcard_key = test_key(1);
        let (_directory, store) = write_store(&format!(
            "*.example {}\n",
            wildcard_key.to_openssh().unwrap()
        ));

        let failure = remember_host_key(&store, "shoot.example", 22, &test_key(2)).unwrap_err();

        assert!(matches!(
            failure,
            TransferError::OtherHostKeyRemembered { .. }
        ));
        assert_eq!(fs::read_to_string(&store).unwrap().lines().count(), 1);
    }

    #[test]
    fn remembering_a_key_for_one_port_ignores_keys_stored_for_another() {
        let (_directory, store) = write_store("");
        remember_host_key(&store, "shoot.example", 22, &test_key(1)).unwrap();

        remember_host_key(&store, "shoot.example", 2222, &test_key(2)).unwrap();

        assert_eq!(
            remembered_keys(&store, "shoot.example", 2222).unwrap(),
            [test_key(2)]
        );
    }

    #[test]
    fn two_threads_remembering_different_first_use_keys_store_exactly_one() {
        for _ in 0..200 {
            let directory = tempfile::tempdir().unwrap();
            let store = directory.path().join("known_hosts");
            let start_together = std::sync::Barrier::new(2);

            let outcomes: Vec<Result<()>> = std::thread::scope(|scope| {
                let racers: Vec<_> = [test_key(1), test_key(2)]
                    .into_iter()
                    .map(|key| {
                        let (store, start_together) = (&store, &start_together);
                        scope.spawn(move || {
                            start_together.wait();
                            remember_host_key(store, "shoot.example", 22, &key)
                        })
                    })
                    .collect();
                racers
                    .into_iter()
                    .map(|racer| racer.join().unwrap())
                    .collect()
            });

            let stored = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
            let refused = outcomes
                .iter()
                .filter(|outcome| {
                    matches!(outcome, Err(TransferError::OtherHostKeyRemembered { .. }))
                })
                .count();
            assert_eq!((stored, refused), (1, 1), "{outcomes:?}");
            assert_eq!(fs::read_to_string(&store).unwrap().lines().count(), 1);
        }
    }

    #[test]
    fn remembering_a_key_after_a_line_without_a_newline_keeps_the_lines_apart() {
        let other_key = test_key(1);
        let (_directory, store) = write_store(&format!(
            "other.example {}",
            other_key.to_openssh().unwrap()
        ));

        remember_host_key(&store, "shoot.example", 22, &test_key(2)).unwrap();

        assert_eq!(
            remembered_keys(&store, "other.example", 22).unwrap(),
            [other_key]
        );
        assert_eq!(
            remembered_keys(&store, "shoot.example", 22).unwrap(),
            [test_key(2)]
        );
    }

    #[test]
    fn writing_the_store_leaves_no_staging_file_behind() {
        let (directory, store) = write_store("");
        remember_host_key(&store, "shoot.example", 22, &test_key(1)).unwrap();
        replace_host_key(&store, "shoot.example", 22, &test_key(2)).unwrap();
        forget_host(&store, "shoot.example", 22).unwrap();

        // the store and its lock
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_store_that_cannot_be_written_names_the_store_in_the_error() {
        let directory = tempfile::tempdir().unwrap();
        let store = directory.path().join("known_hosts");
        fs::create_dir(&store).unwrap();

        let failure = write_store_atomically(&store, "text").unwrap_err();

        let TransferError::KnownHostsUnwritable { path, .. } = failure else {
            panic!("expected an unwritable store, got {failure:?}");
        };
        assert_eq!(path, store.display().to_string());
    }

    #[test]
    fn a_remembered_key_matches_only_its_host_and_port() {
        let (_directory, store) = write_store("");
        let key = test_key(1);
        remember_host_key(&store, "shoot.example", 22, &key).unwrap();

        assert_eq!(remembered_keys(&store, "shoot.example", 22).unwrap(), [key]);
        assert!(
            remembered_keys(&store, "shoot.example", 2222)
                .unwrap()
                .is_empty()
        );
        assert!(
            remembered_keys(&store, "other.example", 22)
                .unwrap()
                .is_empty()
        );
        assert!(
            remembered_keys(&store, "SHOOT.example", 22)
                .unwrap()
                .is_empty()
        );
        assert!(
            remembered_keys(&store, "sub.shoot.example", 22)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn glob_and_negation_patterns_match_openssh_style() {
        let wildcard_key = test_key(1);
        let org_key = test_key(2);
        let (_directory, store) = write_store(&format!(
            "*.example,!private.example {}\n!*.example,*.org {}",
            wildcard_key.to_openssh().unwrap(),
            org_key.to_openssh().unwrap(),
        ));

        assert_eq!(
            remembered_keys(&store, "shoot.example", 22).unwrap(),
            [wildcard_key]
        );
        assert!(
            remembered_keys(&store, "private.example", 22)
                .unwrap()
                .is_empty()
        );
        assert_eq!(remembered_keys(&store, "shoot.org", 22).unwrap(), [org_key]);
    }

    #[test]
    fn a_bracketed_pattern_matches_only_its_port() {
        let key = test_key(1);
        let (_directory, store) =
            write_store(&format!("[127.0.0.*]:2200 {}", key.to_openssh().unwrap()));

        assert_eq!(remembered_keys(&store, "127.0.0.1", 2200).unwrap(), [key]);
        assert!(remembered_keys(&store, "127.0.0.1", 22).unwrap().is_empty());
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
    fn forgetting_a_host_removes_only_its_entries() {
        let (_directory, store) = write_store("");
        let shoot_key = test_key(1);
        let other_key = test_key(2);
        remember_host_key(&store, "shoot.example", 22, &shoot_key).unwrap();
        remember_host_key(&store, "other.example", 22, &other_key).unwrap();
        fs::write(
            &store,
            format!(
                "{}\n# a hand-written comment stays\n",
                fs::read_to_string(&store).unwrap()
            ),
        )
        .unwrap();

        assert!(forget_host(&store, "shoot.example", 22).unwrap());

        assert!(
            remembered_keys(&store, "shoot.example", 22)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            remembered_keys(&store, "other.example", 22).unwrap(),
            [other_key]
        );
        let text = fs::read_to_string(&store).unwrap();
        assert!(text.contains("# a hand-written comment stays"));
        assert!(!forget_host(&store, "shoot.example", 22).unwrap());
    }

    #[test]
    fn replacing_a_host_key_swaps_its_entry() {
        let (_directory, store) = write_store("");
        let old_key = test_key(1);
        let new_key = test_key(2);
        remember_host_key(&store, "shoot.example", 22, &old_key).unwrap();

        replace_host_key(&store, "shoot.example", 22, &new_key).unwrap();

        assert_eq!(
            remembered_keys(&store, "shoot.example", 22).unwrap(),
            [new_key]
        );
        let text = fs::read_to_string(&store).unwrap();
        assert_eq!(text.lines().count(), 1);
    }

    #[test]
    fn a_missing_store_reads_as_empty_and_forgetting_is_a_no_op() {
        let directory = tempfile::tempdir().unwrap();
        let store = directory.path().join("known_hosts");
        assert!(
            remembered_keys(&store, "shoot.example", 22)
                .unwrap()
                .is_empty()
        );
        assert!(!forget_host(&store, "shoot.example", 22).unwrap());
    }

    #[test]
    fn a_malformed_line_is_an_error_rather_than_a_silent_skip() {
        let (_directory, store) = write_store("shoot.example this-is-not-a-key");
        let failure = remembered_keys(&store, "shoot.example", 22).unwrap_err();
        assert!(matches!(failure, TransferError::KnownHostsInvalid { .. }));
    }

    #[test]
    fn fingerprints_use_the_openssh_sha256_form() {
        assert!(fingerprint_of(&test_key(1)).starts_with("SHA256:"));
    }
}
