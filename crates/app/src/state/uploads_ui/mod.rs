mod panel;
mod trust_review;

use photorig_transfer::PresetFile;

use trust_review::ClosedTrustReview;

pub(crate) struct UploadsUi {
    pub(crate) uploads_panel_open: bool,
    pub(crate) upload_presets: PresetFile,
    pub(crate) closed_trust_review: Option<ClosedTrustReview>,
}

impl UploadsUi {
    pub(super) fn new() -> Self {
        Self {
            uploads_panel_open: false,
            upload_presets: PresetFile::default(),
            closed_trust_review: None,
        }
    }

    pub(in crate::state) fn clear_default_destination_flags(&mut self) {
        for preset in &mut self.upload_presets.presets {
            preset.default_destination = false;
        }
    }
}
