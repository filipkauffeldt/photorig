use photorig_core::Channel;

use crate::UpdateError;
use crate::signature::ReleaseKey;
use crate::version::parse_version;

pub const RELEASE_MANIFEST_URL: &str =
    "https://github.com/filipkauffeldt/photorig/releases/latest/download/latest.json";

pub const RELEASE_PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDMwMjQ0N0MxOTg1NDQzNkYKUldSdlExU1l3VWNrTUVrbCt4bHpvSGZFS2hPeXNzNEJ6dzYyejI4RXJmYlMwYmphUDg5OTNJUVoK";

/// Where PhotoRig Dev finds its signed list, and the key it trusts. No other channel has either.
pub const fn dev_address_and_key(channel: Channel) -> Option<(&'static str, &'static str)> {
    match channel {
        Channel::Dev => Some((
            "https://github.com/filipkauffeldt/photorig/releases/download/dev-builds/dev-list.json",
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEREMkYzMTEzMjM4NUU1OTIKUldTUzVZVWpFekV2M1N3SGxUbGtkSlpjK0J5Znh3WHo2ckVvcGVhZmRIekc2T2J0bE5FMjlPWUIK",
        )),
        Channel::Release | Channel::Local => None,
    }
}

#[derive(Clone, Debug)]
pub struct UpdateFeed {
    manifest_url: String,
    release_key: ReleaseKey,
}

impl UpdateFeed {
    pub fn releases() -> Self {
        Self {
            manifest_url: RELEASE_MANIFEST_URL.to_owned(),
            release_key: ReleaseKey::decode(RELEASE_PUBLIC_KEY)
                .expect("the built-in release key is a valid cargo-packager public key"),
        }
    }

    pub fn new(manifest_url: &str, public_key: &str) -> Result<Self, UpdateError> {
        Ok(Self {
            manifest_url: manifest_url.to_owned(),
            release_key: ReleaseKey::decode(public_key)?,
        })
    }

    /// The Dev feed, in a Dev build. A constant, so no other build carries the address or key.
    pub fn dev() -> Option<Self> {
        const ADDRESS_AND_KEY: Option<(&str, &str)> = dev_address_and_key(Channel::CURRENT);
        ADDRESS_AND_KEY.map(|(address, key)| {
            Self::new(address, key).expect("the built-in Dev key is a valid public key")
        })
    }

    pub(crate) fn address_beside(&self, file_name: &str) -> String {
        let folder = (self.manifest_url.rsplit_once('/')).map_or("", |(folder, _)| folder);
        format!("{folder}/{file_name}")
    }

    pub fn manifest_url(&self) -> &str {
        &self.manifest_url
    }

    pub(crate) fn release_key(&self) -> &ReleaseKey {
        &self.release_key
    }
}

const TEST_UPDATES_VARIABLE: &str = "PHOTORIG_TEST_UPDATES";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestUpdates {
    pub manifest_url: String,
    pub pretend_version: String,
    pub public_key: Option<String>,
}

impl TestUpdates {
    pub fn feed(&self) -> Result<UpdateFeed, UpdateError> {
        let public_key = self.public_key.as_deref().unwrap_or(RELEASE_PUBLIC_KEY);
        UpdateFeed::new(&self.manifest_url, public_key)
    }
}

pub fn test_updates_from_environment() -> Result<Option<TestUpdates>, UpdateError> {
    if !test_feeds_allowed() {
        return Ok(None);
    }
    std::env::var(TEST_UPDATES_VARIABLE)
        .ok()
        .filter(|text| !text.trim().is_empty())
        .map(|text| parse_test_updates(&text))
        .transpose()
}

pub fn parse_test_updates(text: &str) -> Result<TestUpdates, UpdateError> {
    let mut fields = text.splitn(3, ',').map(str::trim);
    let manifest_url = fields.next().unwrap_or_default();
    let pretend_version = fields.next().unwrap_or_default();
    let public_key = fields.next().filter(|key| !key.is_empty());
    if manifest_url.is_empty() || parse_version(pretend_version).is_err() {
        return Err(UpdateError::MalformedTestUpdates);
    }
    Ok(TestUpdates {
        manifest_url: manifest_url.to_owned(),
        pretend_version: pretend_version.to_owned(),
        public_key: public_key.map(str::to_owned),
    })
}

pub(crate) fn test_feeds_allowed() -> bool {
    cfg!(debug_assertions) || cfg!(feature = "test-feed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_feed_uses_the_built_in_key() {
        let feed = UpdateFeed::releases();
        assert_eq!(feed.manifest_url(), RELEASE_MANIFEST_URL);
    }

    #[test]
    fn only_the_dev_channel_has_a_dev_feed() {
        for channel in [Channel::Release, Channel::Local] {
            assert_eq!(dev_address_and_key(channel), None);
        }
        let (address, key) = dev_address_and_key(Channel::Dev).expect("Dev has a feed");
        assert!(UpdateFeed::new(address, key).is_ok());
        assert_ne!(key, RELEASE_PUBLIC_KEY);
    }

    #[test]
    fn a_feed_with_an_unreadable_key_is_refused() {
        assert!(matches!(
            UpdateFeed::new("http://127.0.0.1:1/latest.json", "bm90IGEga2V5"),
            Err(UpdateError::MalformedPublicKey)
        ));
    }

    #[test]
    fn test_updates_name_a_feed_and_a_pretend_version() {
        let test_updates = parse_test_updates("http://127.0.0.1:8080/latest.json,0.1.0")
            .expect("a url and a version parse");
        assert_eq!(
            test_updates,
            TestUpdates {
                manifest_url: "http://127.0.0.1:8080/latest.json".to_owned(),
                pretend_version: "0.1.0".to_owned(),
                public_key: None,
            }
        );
    }

    #[test]
    fn test_updates_may_name_their_own_public_key() {
        let test_updates = parse_test_updates(&format!(
            "http://127.0.0.1:8080/latest.json,0.1.0,{RELEASE_PUBLIC_KEY}"
        ))
        .expect("a url, a version and a key parse");
        assert_eq!(test_updates.public_key.as_deref(), Some(RELEASE_PUBLIC_KEY));
        assert!(test_updates.feed().is_ok());
    }

    #[test]
    fn test_updates_without_a_key_use_the_release_key() {
        let test_updates = parse_test_updates("http://127.0.0.1:8080/latest.json,0.1.0")
            .expect("a url and a version parse");
        assert!(test_updates.feed().is_ok());
    }

    #[test]
    fn test_updates_with_an_unreadable_key_are_refused_when_used() {
        let test_updates = parse_test_updates("http://127.0.0.1:8080/latest.json,0.1.0,bm9wZQ==")
            .expect("the key is checked when the feed is made");
        assert!(matches!(
            test_updates.feed(),
            Err(UpdateError::MalformedPublicKey)
        ));
    }

    #[test]
    fn test_updates_without_a_version_are_refused() {
        assert!(parse_test_updates("http://127.0.0.1:8080/latest.json").is_err());
        assert!(parse_test_updates("http://127.0.0.1:8080/latest.json,soon").is_err());
        assert!(parse_test_updates(",0.1.0").is_err());
    }
}
