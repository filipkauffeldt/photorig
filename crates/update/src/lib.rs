mod error;
mod feed;
mod manifest;
mod signature;
mod version;

pub use error::UpdateError;
pub use feed::{
    RELEASE_MANIFEST_URL, RELEASE_PUBLIC_KEY, TestUpdates, UpdateFeed, parse_test_updates,
};
pub use version::is_release_version;
