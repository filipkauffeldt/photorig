use photorig_transfer::DestinationPreset;

use super::UploadsUi;

impl UploadsUi {
    pub(crate) fn stage_panel_open(&mut self, open: bool) {
        self.panel_open = open;
    }

    pub(crate) fn stage_presets(&mut self, presets: Vec<DestinationPreset>) {
        self.presets.presets = presets;
    }
}
