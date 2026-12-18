use photorig_transfer::PresetFile;

use super::connection_trust::ClosedTrustReview;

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
}
