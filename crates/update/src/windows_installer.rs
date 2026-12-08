use std::process::Command;

use tempfile::NamedTempFile;

use crate::UpdateError;
use crate::install::install_failure;

const PASSIVE_WITH_PROGRESS: &str = "/P";
const RELAUNCH_WHEN_DONE: &str = "/R";
const KEEP_EXISTING_SHORTCUTS: &str = "/NS";

pub(crate) fn start_windows_installer(downloaded: NamedTempFile) -> Result<(), UpdateError> {
    let installer = downloaded
        .into_temp_path()
        .keep()
        .map_err(install_failure)?;
    Command::new(installer)
        .args([
            PASSIVE_WITH_PROGRESS,
            RELAUNCH_WHEN_DONE,
            KEEP_EXISTING_SHORTCUTS,
        ])
        .spawn()
        .map(drop)
        .map_err(install_failure)
}
