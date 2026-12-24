mod appimage;
mod check;
mod dev_list;
mod disk_image;
mod download;
mod error;
mod feed;
mod http;
mod install;
mod install_kind;
mod mac_app;
mod manifest;
mod rpm;
mod self_test;
mod signature;
mod staging;
mod version;
mod windows_installer;

pub use check::{AvailableUpdate, UpdateCheck, check_for_update};
pub use dev_list::{
    DEV_LIST_NAME, DevBuild, DevFile, DevIdentity, DevList, DevPullRequest, DevSource,
    LARGEST_DEV_FILE, dev_release_tag, dev_update, fetch_dev_list, plain_title,
};
pub use download::{
    DownloadProgress, DownloadedUpdate, download_disk_image_fallback, download_update,
};
pub use error::UpdateError;
pub use feed::{
    RELEASE_MANIFEST_URL, RELEASE_PUBLIC_KEY, TestUpdates, UpdateFeed, dev_address_and_key,
    parse_test_updates, test_updates_from_environment,
};
pub use install::{
    InstallOutcome, Relaunch, install_update, install_with_disk_image_fallback,
    start_installed_version,
};
pub use install_kind::{InstallKind, install_kind_for_this_computer};
pub use self_test::run_self_test_if_requested;
pub use version::is_release_version;
