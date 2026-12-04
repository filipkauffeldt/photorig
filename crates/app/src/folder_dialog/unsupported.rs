use rune::raw_window_handle::RawWindowHandle;

use super::{FolderDialogAnswer, FolderDialogError};

pub(super) type Parent = ();

pub(super) fn parent_of(_: RawWindowHandle) -> Result<Parent, FolderDialogError> {
    Err(FolderDialogError::Unsupported)
}

pub(super) fn pick_folder(_: Parent) -> FolderDialogAnswer {
    Err(FolderDialogError::Unsupported)
}
