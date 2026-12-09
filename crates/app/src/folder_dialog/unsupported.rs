use std::path::Path;

use rune::raw_window_handle::RawWindowHandle;

use super::{FolderDialogAnswer, FolderDialogError};

pub(super) type Parent = std::convert::Infallible;

pub(super) fn parent_of(_: RawWindowHandle) -> Result<Parent, FolderDialogError> {
    Err(FolderDialogError::Unsupported)
}

pub(super) fn pick_folder(_: Parent, _: Option<&Path>) -> FolderDialogAnswer {
    Err(FolderDialogError::Unsupported)
}
