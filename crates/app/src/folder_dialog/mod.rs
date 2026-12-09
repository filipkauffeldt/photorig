#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
use portal as platform;

#[cfg(windows)]
mod common_item_dialog;
#[cfg(windows)]
use common_item_dialog as platform;

#[cfg(not(any(target_os = "linux", windows)))]
mod unsupported;
#[cfg(not(any(target_os = "linux", windows)))]
use unsupported as platform;

mod main_window;

use std::path::PathBuf;

pub(crate) use main_window::MainWindow;

pub(crate) const TITLE: &str = "Open folder";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum FolderDialogBackend {
    #[default]
    Scripted,
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderChoice {
    pub(crate) folders: Vec<PathBuf>,
    pub(crate) includes_subfolders: bool,
}

pub(crate) type FolderDialogAnswer = Result<Option<FolderChoice>, FolderDialogError>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum FolderDialogError {
    #[error("the window is not open: {0}")]
    NoWindow(String),
    #[error("cannot start the folder dialog thread")]
    StartThread(#[source] std::io::Error),
    #[cfg(target_os = "linux")]
    #[error("cannot ask the desktop portal")]
    Portal(#[from] zbus::Error),
    #[cfg(target_os = "linux")]
    #[error("the desktop portal went away")]
    PortalGone,
    #[cfg(target_os = "linux")]
    #[error("the desktop portal answered with status {0}")]
    PortalStatus(u32),
    #[cfg(target_os = "linux")]
    #[error("the desktop portal chose something that is not a local folder: {0}")]
    NotALocalFolder(String),
    #[cfg(windows)]
    #[error("the Windows folder dialog failed")]
    Windows(#[from] windows::core::Error),
    #[cfg(not(any(target_os = "linux", windows)))]
    #[error("no folder dialog with a checkbox on this system")]
    Unsupported,
    #[cfg(test)]
    #[error("scripted failure")]
    ScriptedFailure,
}

pub(crate) fn show_native_dialog(
    window: &MainWindow,
    start: Option<PathBuf>,
    deliver: impl FnOnce(FolderDialogAnswer) + Send + 'static,
) -> Result<(), FolderDialogError> {
    let parent = window.read_raw_handle(platform::parent_of)??;
    std::thread::Builder::new()
        .name("folder-dialog".into())
        .spawn(move || deliver(platform::pick_folder(parent, start.as_deref())))
        .map_err(FolderDialogError::StartThread)?;
    Ok(())
}
