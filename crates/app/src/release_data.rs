use std::path::{Path, PathBuf};

use photorig_core::Channel;

use crate::error::AppError;
use crate::options::Options;

// Their default file systems take two spellings of a name that differ in case for one file.
const FILE_NAMES_IGNORE_CASE: bool = cfg!(any(windows, target_os = "macos"));

pub(crate) fn refuse_the_release_apps_data(options: &Options) -> Result<(), AppError> {
    let release_folders: Vec<PathBuf> = [dirs::config_dir(), dirs::data_dir()]
        .into_iter()
        .flatten()
        .map(|folder| folder.join(Channel::Release.data_folder("")))
        .collect();
    let named = [
        &options.config_directory,
        &options.settings,
        &options.keymap,
    ];
    refuse_paths_inside(
        options.channel,
        named.into_iter().flatten(),
        &release_folders,
    )
}

fn refuse_paths_inside<'path>(
    channel: Channel,
    named: impl IntoIterator<Item = &'path PathBuf>,
    release_folders: &[PathBuf],
) -> Result<(), AppError> {
    if channel == Channel::Release {
        return Ok(());
    }
    let release_folders: Vec<PathBuf> = release_folders
        .iter()
        .map(|folder| comparable(folder))
        .collect();
    let refused = named.into_iter().find(|path| {
        let path = comparable(path);
        release_folders
            .iter()
            .any(|folder| path.starts_with(folder))
    });
    match refused {
        Some(path) => Err(AppError::ReleaseData {
            path: path.clone(),
            app_name: channel.app_name(),
        }),
        None => Ok(()),
    }
}

// The real location of the part that exists, followed by the rest as it was written.
fn comparable(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let real = absolute.ancestors().find_map(|ancestor| {
        let real = photorig_core::path::canonicalize(ancestor).ok()?;
        let rest = absolute.strip_prefix(ancestor).ok()?;
        Some(real.join(rest))
    });
    let real = real.unwrap_or(absolute);
    match FILE_NAMES_IGNORE_CASE {
        true => real.to_string_lossy().to_lowercase().into(),
        false => real,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_release_app_opens_the_release_apps_folders() {
        let root = tempfile::tempdir().unwrap();
        let release = root.path().join("photorig");
        std::fs::create_dir(&release).unwrap();
        let release_folders = [release.clone(), root.path().join("data/photorig")];
        let refused = |channel, path: PathBuf| {
            refuse_paths_inside(channel, [&path], &release_folders).is_err()
        };

        for channel in [Channel::Dev, Channel::Local] {
            assert!(refused(channel, release.clone()));
            assert!(refused(channel, release.join("../photorig/settings.toml")));
            assert!(refused(channel, root.path().join("data/photorig")));
            assert!(!refused(channel, root.path().join("photorig-dev")));
            assert!(!refused(channel, root.path().to_owned()));
        }
        assert!(!refused(Channel::Release, release.clone()));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_release_apps_folder_is_that_folder() {
        let root = tempfile::tempdir().unwrap();
        let release = root.path().join("photorig");
        let link = root.path().join("link");
        std::fs::create_dir(&release).unwrap();
        std::os::unix::fs::symlink(&release, &link).unwrap();

        let refused = refuse_paths_inside(Channel::Dev, [&link], &[release]);

        assert!(refused.is_err());
    }
}
