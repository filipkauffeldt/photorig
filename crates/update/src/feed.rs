use crate::UpdateError;
use crate::signature::ReleaseKey;
use crate::version::parse_version;

pub const RELEASE_MANIFEST_URL: &str =
    "https://github.com/filipkauffeldt/photorig/releases/latest/download/latest.json";

pub const RELEASE_PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDMwMjQ0N0MxOTg1NDQzNkYKUldSdlExU1l3VWNrTUVrbCt4bHpvSGZFS2hPeXNzNEJ6dzYyejI4RXJmYlMwYmphUDg5OTNJUVoK";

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

    pub fn manifest_url(&self) -> &str {
        &self.manifest_url
    }

    pub(crate) fn release_key(&self) -> &ReleaseKey {
        &self.release_key
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestUpdates {
    pub manifest_url: String,
    pub pretend_version: String,
}

pub fn parse_test_updates(text: &str) -> Result<TestUpdates, UpdateError> {
    let Some((manifest_url, pretend_version)) = text.split_once(',') else {
        return Err(UpdateError::MalformedTestUpdates);
    };
    let manifest_url = manifest_url.trim();
    let pretend_version = pretend_version.trim();
    if manifest_url.is_empty() || parse_version(pretend_version).is_err() {
        return Err(UpdateError::MalformedTestUpdates);
    }
    Ok(TestUpdates {
        manifest_url: manifest_url.to_owned(),
        pretend_version: pretend_version.to_owned(),
    })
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
            }
        );
    }

    #[test]
    fn test_updates_without_a_version_are_refused() {
        assert!(parse_test_updates("http://127.0.0.1:8080/latest.json").is_err());
        assert!(parse_test_updates("http://127.0.0.1:8080/latest.json,soon").is_err());
        assert!(parse_test_updates(",0.1.0").is_err());
    }
}
