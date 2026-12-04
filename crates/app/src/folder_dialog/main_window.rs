use std::sync::{Arc, OnceLock};

use rune::WindowHandle;
use rune::raw_window_handle::RawWindowHandle;

use super::FolderDialogError;

#[derive(Clone, Default)]
pub(crate) struct MainWindow(Arc<OnceLock<WindowHandle>>);

impl MainWindow {
    pub(crate) fn remember(&self, window: &WindowHandle) {
        self.0.set(window.clone()).ok();
    }

    pub(super) fn read_raw_handle<Wanted>(
        &self,
        read: impl FnOnce(RawWindowHandle) -> Wanted,
    ) -> Result<Wanted, FolderDialogError> {
        let Some(window) = self.0.get() else {
            return Err(FolderDialogError::NoWindow("never opened".into()));
        };
        window
            .with_raw_handle(|handle| read(handle.as_raw()))
            .map_err(FolderDialogError::NoWindow)
    }
}
