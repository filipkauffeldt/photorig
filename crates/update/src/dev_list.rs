//! The signed list of PhotoRig Dev builds, which holds the newest build of main.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use photorig_core::DEV_UPDATER_FORMAT;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::UpdateError;
use crate::check::{AvailableUpdate, available_update};
use crate::feed::UpdateFeed;
use crate::http::fetch_manifest_text;
use crate::install_kind::InstallKind;
use crate::manifest::{ExpectedContents, PackageFormat, PackageLink, ReleaseManifest};
use crate::signature::{PackageSignature, SignatureCheck};

pub const DEV_LIST_NAME: &str = "dev-list.json";

const LIST_FORMAT: u32 = 1;
pub const LARGEST_DEV_FILE: u64 = 500 * 1024 * 1024;
const COMMIT_DIGITS: usize = 40;
const SHA256_DIGITS: usize = 64;
// The version every Dev installer carries, from packaging/channels/dev.toml.
const DEV_VERSION: &str = "0.0.0-dev";
const MARKER_START: &str = "photorig-build:";
const LONGEST_MARKER: usize = 128;
const RELEASE_TAG_START: &str = "dev-builds-";
const LONGEST_RELEASE_NUMBER: usize = 20;

/// The release one publish of the list makes. Digits only, so that clean-up can tell it from every
/// other tag: the workflow run's number, then two digits for its attempt.
pub fn dev_release_tag(run_number: u64, run_attempt: u64) -> String {
    format!("{RELEASE_TAG_START}{}", run_number * 100 + run_attempt)
}

/// What a Dev build knows about itself, compiled in by the Package workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevIdentity {
    pub commit: String,
    /// Seconds since 1970.
    pub built: u64,
}

impl DevIdentity {
    /// Reads `photorig-build:<format>:main:<commit>:<built>;`, which `crates/app/build.rs`
    /// compiles in. A build of another format updates differently and has no identity here.
    pub fn from_marker(marker: &str) -> Option<Self> {
        let mut fields = marker
            .strip_prefix(MARKER_START)?
            .strip_suffix(';')?
            .split(':');
        if fields.next()?.parse() != Ok(DEV_UPDATER_FORMAT) || fields.next()? != "main" {
            return None;
        }
        let (commit, built) = (fields.next()?, fields.next()?);
        if fields.next().is_some() {
            return None;
        }
        Some(Self {
            commit: is_hex(commit, COMMIT_DIGITS).then(|| commit.to_owned())?,
            built: built.parse().ok()?,
        })
    }

    pub fn marker(&self) -> String {
        format!(
            "{MARKER_START}{DEV_UPDATER_FORMAT}:main:{}:{};",
            self.commit, self.built
        )
    }

    /// The one identity a built program carries; none when it has no marker or two that differ.
    pub fn found_in(program: &[u8]) -> Option<Self> {
        let start = MARKER_START.as_bytes();
        let mut found: Option<Self> = None;
        for at in 0..program.len().saturating_sub(start.len()) {
            if !program[at..].starts_with(start) {
                continue;
            }
            let rest = &program[at..program.len().min(at + LONGEST_MARKER)];
            let identity = rest
                .iter()
                .position(|&byte| byte == b';')
                .and_then(|end| std::str::from_utf8(&rest[..=end]).ok())
                .and_then(Self::from_marker);
            match (identity, &found) {
                (Some(identity), None) => found = Some(identity),
                (Some(identity), Some(first)) if identity != *first => return None,
                _ => {}
            }
        }
        found
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevList {
    pub format: u32,
    /// Seconds since 1970.
    pub published: u64,
    /// The tag of the release that holds every file listed.
    pub release: String,
    pub main: Option<DevBuild>,
    /// Written empty: PhotoRig Dev installed while the list also held pull requests can't read
    /// one without it.
    pub pull_requests: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevBuild {
    pub commit: String,
    /// Seconds since 1970.
    pub built: u64,
    /// The Package run that made the files.
    pub run: u64,
    pub files: Vec<DevFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevFile {
    pub format: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub signature: String,
}

#[derive(Deserialize)]
struct SignedList {
    list: String,
    signature: String,
}

impl DevList {
    pub fn new(published: u64, release: String, main: Option<DevBuild>) -> Self {
        Self {
            format: LIST_FORMAT,
            published,
            release,
            main,
            pull_requests: Vec::new(),
        }
    }

    /// Checks the signature before reading anything else, then the bounds of what it reads.
    pub fn read_signed(signed: &str, feed: &UpdateFeed) -> Result<Self, UpdateError> {
        let signed: SignedList = serde_json::from_str(signed).map_err(|_| unreadable())?;
        let bytes = STANDARD.decode(&signed.list).map_err(|_| unreadable())?;
        check_the_list_signature(&bytes, &signed.signature, feed)?;
        let list: Self = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
        if list.format != LIST_FORMAT || !list.is_within_bounds() {
            return Err(unreadable());
        }
        Ok(list)
    }

    fn is_within_bounds(&self) -> bool {
        is_a_dev_release(&self.release) && self.main.iter().all(is_a_plain_build)
    }
}

fn is_a_dev_release(tag: &str) -> bool {
    tag.strip_prefix(RELEASE_TAG_START).is_some_and(|number| {
        (1..=LONGEST_RELEASE_NUMBER).contains(&number.len())
            && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn is_a_plain_build(build: &DevBuild) -> bool {
    is_hex(&build.commit, COMMIT_DIGITS) && build.files.iter().all(is_a_plain_file)
}

fn is_a_plain_file(file: &DevFile) -> bool {
    let is_plain_name = !file.name.starts_with('.')
        && file
            .name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "._-".contains(character));
    is_plain_name && file.size <= LARGEST_DEV_FILE && is_hex(&file.sha256, SHA256_DIGITS)
}

fn is_hex(text: &str, digits: usize) -> bool {
    text.len() == digits && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn unreadable() -> UpdateError {
    UpdateError::UnreadableDevList
}

fn check_the_list_signature(
    bytes: &[u8],
    signature: &str,
    feed: &UpdateFeed,
) -> Result<(), UpdateError> {
    let mismatch = |_| UpdateError::ListSignatureMismatch;
    let signature = PackageSignature::decode(signature).map_err(mismatch)?;
    let mut check = SignatureCheck::start(feed.release_key(), &signature).map_err(mismatch)?;
    check.add(bytes);
    check.finish().map_err(mismatch)
}

pub fn fetch_dev_list(feed: &UpdateFeed) -> Result<DevList, UpdateError> {
    let signed = fetch_manifest_text(feed.manifest_url()).map_err(|error| match error {
        UpdateError::UnexpectedStatus { status: 404 } => UpdateError::NoDevBuilds,
        other => other,
    })?;
    DevList::read_signed(&signed, feed)
}

/// The download of a listed build for this computer, to be installed like any update.
pub fn dev_update(
    feed: &UpdateFeed,
    release: &str,
    build: &DevBuild,
    install_kind: &InstallKind,
) -> Result<AvailableUpdate, UpdateError> {
    let packages = build
        .files
        .iter()
        .filter_map(|file| {
            Some(PackageLink {
                format: PackageFormat::named(&file.format)?,
                url: feed.address_in_release(release, &file.name),
                signature: file.signature.clone(),
                expected: Some(ExpectedContents {
                    size: file.size,
                    sha256: file.sha256.clone(),
                }),
            })
        })
        .collect();
    let manifest = ReleaseManifest {
        version: Version::parse(DEV_VERSION).expect("the Dev version is a version"),
        notes: String::new(),
        packages,
    };
    available_update(&manifest, install_kind)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn signed(list: &[u8]) -> (String, UpdateFeed) {
        let pair = minisign::KeyPair::generate_unencrypted_keypair().expect("key generation works");
        let public_key = STANDARD.encode(pair.pk.to_box().expect("public key boxes").to_string());
        let signature =
            minisign::sign(None, &pair.sk, Cursor::new(list), None, None).expect("signing works");
        let signed = serde_json::json!({
            "list": STANDARD.encode(list),
            "signature": STANDARD.encode(signature.to_string()),
        });
        let feed = UpdateFeed::new("http://127.0.0.1:1/dev-list.json", &public_key)
            .expect("the key decodes");
        (signed.to_string(), feed)
    }

    fn listed(file_name: &str) -> DevList {
        let build = DevBuild {
            commit: COMMIT.to_owned(),
            built: 100,
            run: 7,
            files: vec![DevFile {
                format: "nsis".to_owned(),
                name: file_name.to_owned(),
                size: 3,
                sha256: "0".repeat(64),
                signature: "c2ln".to_owned(),
            }],
        };
        DevList::new(200, dev_release_tag(12, 1), Some(build))
    }

    fn read(list: &DevList) -> Result<DevList, UpdateError> {
        let (signed, feed) = signed(&serde_json::to_vec(list).expect("the list serializes"));
        DevList::read_signed(&signed, &feed)
    }

    // PhotoRig Dev installed while the list held pull requests reads it by these fields, all of
    // them required, and offers main to a pull request's build that is not listed.
    #[derive(Deserialize)]
    struct ListAsReadBefore {
        format: u32,
        published: u64,
        release: String,
        main: Option<DevBuild>,
        pull_requests: Vec<serde_json::Value>,
    }

    #[test]
    fn a_signed_list_reads_back_and_still_reads_as_it_did_with_pull_requests() {
        let list = listed("photorig-dev-main.exe");

        let bytes = serde_json::to_vec(&list).expect("the list serializes");
        let before: ListAsReadBefore = serde_json::from_slice(&bytes).expect("the old fields");

        assert_eq!(read(&list).expect("the list reads"), list);
        assert_eq!((before.format, before.published), (1, 200));
        assert_eq!(before.release, "dev-builds-1201");
        assert_eq!(before.main, list.main);
        assert!(before.pull_requests.is_empty());
    }

    #[test]
    fn a_list_with_anything_out_of_bounds_is_unreadable() {
        let mut newer = listed("a.exe");
        newer.format = 2;
        let mut short_commit = listed("a.exe");
        short_commit.main.as_mut().unwrap().commit = "abc".to_owned();

        let released_as = |release: &str| DevList {
            release: release.to_owned(),
            ..listed("a.exe")
        };
        assert_eq!(dev_release_tag(12, 1), "dev-builds-1201");

        for hostile in [
            released_as("v0.1.5"),
            released_as("dev-builds-"),
            released_as("dev-builds-1201/../../v0.1.5"),
            released_as("dev-builds-1201-2"),
            newer,
            short_commit,
            listed("../a.exe"),
            listed("https://example.com/a.exe"),
            listed(".hidden"),
        ] {
            assert!(matches!(
                read(&hostile),
                Err(UpdateError::UnreadableDevList)
            ));
        }
    }

    #[test]
    fn a_list_changed_or_signed_by_another_key_is_refused_before_it_is_read() {
        let (signed_list, feed) = signed(b"not even json");
        let (_, other_feed) = signed(b"other");
        let changed = signed_list.replace(&STANDARD.encode(b"not even json"), "eHl6");

        for (text, feed) in [(&signed_list, &other_feed), (&changed, &feed)] {
            assert!(matches!(
                DevList::read_signed(text, feed),
                Err(UpdateError::ListSignatureMismatch)
            ));
        }
    }

    #[test]
    fn an_identity_is_read_only_from_a_whole_marker() {
        let identity = DevIdentity {
            commit: COMMIT.to_owned(),
            built: 5,
        };
        assert_eq!(
            DevIdentity::from_marker(&identity.marker()),
            Some(identity.clone())
        );
        let start = format!("photorig-build:{DEV_UPDATER_FORMAT}");
        for broken in [
            String::new(),
            format!("{start}:main:abc:5;"),
            // As a pull request's build was marked.
            format!("{start}:pr-284:{COMMIT}:5;"),
            format!("{start}:main:{COMMIT};"),
            format!("{start}:main:{COMMIT}:5:6;"),
            format!("{start}:main:{COMMIT}:5"),
            // As built before the list had a format, and by a later one.
            format!("photorig-build:main:{COMMIT}:5;"),
            format!("photorig-build:{}:main:{COMMIT}:5;", DEV_UPDATER_FORMAT + 1),
        ] {
            assert_eq!(DevIdentity::from_marker(&broken), None, "{broken}");
        }

        let one = identity.marker();
        let other = DevIdentity {
            built: 6,
            ..identity.clone()
        }
        .marker();
        let program = |parts: &[&str]| parts.join("\0bytes\0").into_bytes();
        let unrelated = "photorig-build:{}:";
        assert_eq!(
            DevIdentity::found_in(&program(&[unrelated, &one, &one])),
            Some(identity)
        );
        assert_eq!(DevIdentity::found_in(&program(&[&one, &other])), None);
        assert_eq!(DevIdentity::found_in(&program(&[unrelated])), None);
    }
}
