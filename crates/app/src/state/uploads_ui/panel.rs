use super::UploadsUi;

impl UploadsUi {
    pub(crate) fn panel_is_open(&self) -> bool {
        self.panel_open
    }

    pub(crate) fn toggle_panel(&mut self) {
        self.panel_open = !self.panel_open;
    }
}
