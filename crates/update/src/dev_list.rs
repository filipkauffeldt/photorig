//! The signed list of PhotoRig Dev builds: one of main and one per open pull request.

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
const MOST_PULL_REQUESTS: usize = 200;
const LONGEST_TITLE_IN_CHARACTERS: usize = 80;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevSource {
    Main,
    PullRequest(u32),
}

impl DevSource {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "main" => Some(Self::Main),
            _ => text
                .strip_prefix("pr-")?
                .parse()
                .ok()
                .map(Self::PullRequest),
        }
    }
}

impl std::fmt::Display for DevSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Main => formatter.write_str("main"),
            Self::PullRequest(number) => write!(formatter, "pr-{number}"),
        }
    }
}

/// What a Dev build knows about itself, compiled in by the Package workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevIdentity {
    pub source: DevSource,
    pub commit: String,
    /// Seconds since 1970.
    pub built: u64,
}

impl DevIdentity {
    /// Reads `photorig-build:<format>:<source>:<commit>:<built>;`, which `crates/app/build.rs`
    /// compiles in. A build of another format updates differently and has no identity here.
    pub fn from_marker(marker: &str) -> Option<Self> {
        let mut fields = marker
            .strip_prefix(MARKER_START)?
            .strip_suffix(';')?
            .split(':');
        if fields.next()?.parse() != Ok(DEV_UPDATER_FORMAT) {
            return None;
        }
        let (source, commit, built) = (fields.next()?, fields.next()?, fields.next()?);
        if fields.next().is_some() {
            return None;
        }
        Some(Self {
            source: DevSource::parse(source)?,
            commit: is_hex(commit, COMMIT_DIGITS).then(|| commit.to_owned())?,
            built: built.parse().ok()?,
        })
    }

    pub fn marker(&self) -> String {
        format!(
            "{MARKER_START}{DEV_UPDATER_FORMAT}:{}:{}:{};",
            self.source, self.commit, self.built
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
    /// Every open pull request of the repository itself, with or without a build.
    pub pull_requests: Vec<DevPullRequest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevPullRequest {
    pub number: u32,
    pub title: String,
    pub build: Option<DevBuild>,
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
    pub fn new(
        published: u64,
        release: String,
        main: Option<DevBuild>,
        pull_requests: Vec<DevPullRequest>,
    ) -> Self {
        Self {
            format: LIST_FORMAT,
            published,
            release,
            main,
            pull_requests,
        }
    }

    /// Checks the signature before reading anything else, then the bounds of what it reads.
    pub fn read_signed(signed: &str, feed: &UpdateFeed) -> Result<Self, UpdateError> {
        let signed: SignedList = serde_json::from_str(signed).map_err(|_| unreadable())?;
        let bytes = STANDARD.decode(&signed.list).map_err(|_| unreadable())?;
        check_the_list_signature(&bytes, &signed.signature, feed)?;
        let mut list: Self = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
        if list.format != LIST_FORMAT || !list.is_within_bounds() {
            return Err(unreadable());
        }
        for pull_request in &mut list.pull_requests {
            pull_request.title = plain_title(&pull_request.title);
        }
        Ok(list)
    }

    pub fn build_of(&self, source: DevSource) -> Option<&DevBuild> {
        match source {
            DevSource::Main => self.main.as_ref(),
            DevSource::PullRequest(number) => self.pull_request(number)?.build.as_ref(),
        }
    }

    pub fn pull_request(&self, number: u32) -> Option<&DevPullRequest> {
        self.pull_requests
            .iter()
            .find(|pull_request| pull_request.number == number)
    }

    fn is_within_bounds(&self) -> bool {
        let builds = self
            .pull_requests
            .iter()
            .filter_map(|pull| pull.build.as_ref());
        is_a_dev_release(&self.release)
            && self.pull_requests.len() <= MOST_PULL_REQUESTS
            && builds.chain(&self.main).all(is_a_plain_build)
    }
}

/// A title as plain text: nothing that controls, hides or reorders characters, and not too long.
pub fn plain_title(title: &str) -> String {
    let visible: String = title
        .chars()
        .filter(|&character| !character.is_control() && !is_invisible_or_directional(character))
        .take(LONGEST_TITLE_IN_CHARACTERS)
        .collect();
    visible.trim().to_owned()
}

// Unicode's zero-width characters, line separators and bidirectional controls.
fn is_invisible_or_directional(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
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

    fn listed(title: &str, file_name: &str) -> DevList {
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
        DevList::new(
            200,
            dev_release_tag(12, 1),
            None,
            vec![DevPullRequest {
                number: 284,
                title: title.to_owned(),
                build: Some(build),
            }],
        )
    }

    fn read(list: &DevList) -> Result<DevList, UpdateError> {
        let (signed, feed) = signed(&serde_json::to_vec(list).expect("the list serializes"));
        DevList::read_signed(&signed, &feed)
    }

    #[test]
    fn a_signed_list_reads_back_with_its_titles_as_plain_text() {
        let list = listed("Copy\u{202E} a\n crop\u{200B}", "photorig-dev-pr284.exe");

        let read = read(&list).expect("the list reads");

        assert_eq!(read.pull_requests[0].title, "Copy a crop");
        assert_eq!(
            read.build_of(DevSource::PullRequest(284)),
            list.build_of(DevSource::PullRequest(284))
        );
        assert_eq!(plain_title(&"long ".repeat(40)).chars().count(), 79);
    }

    #[test]
    fn a_list_with_anything_out_of_bounds_is_unreadable() {
        let mut newer = listed("a", "a.exe");
        newer.format = 2;
        let mut crowded = listed("a", "a.exe");
        crowded.pull_requests = vec![crowded.pull_requests[0].clone(); MOST_PULL_REQUESTS + 1];
        let mut short_commit = listed("a", "a.exe");
        short_commit.pull_requests[0].build.as_mut().unwrap().commit = "abc".to_owned();

        let released_as = |release: &str| DevList {
            release: release.to_owned(),
            ..listed("a", "a.exe")
        };
        assert_eq!(dev_release_tag(12, 1), "dev-builds-1201");

        for hostile in [
            released_as("v0.1.5"),
            released_as("dev-builds-"),
            released_as("dev-builds-1201/../../v0.1.5"),
            released_as("dev-builds-1201-2"),
            newer,
            crowded,
            short_commit,
            listed("a", "../a.exe"),
            listed("a", "https://example.com/a.exe"),
            listed("a", ".hidden"),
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
            source: DevSource::PullRequest(284),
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
            format!("{start}:dev:{COMMIT}:5;"),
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
