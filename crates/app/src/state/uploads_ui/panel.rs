use super::UploadsUi;

impl UploadsUi {
    pub(crate) fn toggle_panel(&mut self) {
        self.uploads_panel_open = !self.uploads_panel_open;
    }
}
