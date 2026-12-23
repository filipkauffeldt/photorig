use photorig_transfer::DestinationPreset;

use super::UploadsUi;
#[cfg(test)]
use crate::send::SendOptions;

impl UploadsUi {
    pub(crate) fn stage_panel_open(&mut self, open: bool) {
        self.panel_open = open;
    }

    pub(crate) fn stage_presets(&mut self, presets: Vec<DestinationPreset>) {
        self.presets.presets = presets;
    }

    #[cfg(test)]
    pub(crate) fn stage_send_options(&mut self, id: &str, options: SendOptions) {
        self.send_options.insert(id.to_owned(), options);
    }
}
