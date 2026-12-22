use crate::UpdateError;
use crate::feed::UpdateFeed;
use crate::http::fetch_feed_file;
use crate::signature::check_signature;

// cargo-packager signs a file into `<file>.sig`.
const SIGNATURE_SUFFIX: &str = ".sig";

pub(crate) fn fetch_signed_manifest(feed: &UpdateFeed) -> Result<String, UpdateError> {
    let manifest = match fetch_manifest_and_check_its_signature(feed) {
        // A release published between the two requests pairs one release's manifest with another's signature.
        Err(UpdateError::UnsignedManifest | UpdateError::UnverifiedManifest) => {
            fetch_manifest_and_check_its_signature(feed)
        }
        outcome => outcome,
    }?;
    String::from_utf8(manifest).map_err(|error| UpdateError::MalformedManifest {
        message: error.to_string(),
    })
}

fn fetch_manifest_and_check_its_signature(feed: &UpdateFeed) -> Result<Vec<u8>, UpdateError> {
    let manifest = fetch_feed_file(feed.manifest_url())?;
    let signature = fetch_signature_of(feed.manifest_url())?;
    check_signature(feed.release_key(), &signature, &manifest)
        .map_err(|_| UpdateError::UnverifiedManifest)?;
    Ok(manifest)
}

fn fetch_signature_of(url: &str) -> Result<Vec<u8>, UpdateError> {
    match fetch_feed_file(&format!("{url}{SIGNATURE_SUFFIX}")) {
        Err(UpdateError::UnexpectedStatus { status: 404 }) => Err(UpdateError::UnsignedManifest),
        outcome => outcome,
    }
}
