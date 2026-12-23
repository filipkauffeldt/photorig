mod invariants;
mod panel;
mod presets;
mod staging;
mod trust_review;

use photorig_transfer::PresetFile;

use trust_review::ClosedTrustReview;

pub(crate) struct UploadsUi {
    panel_open: bool,
    presets: PresetFile,
    closed_trust_review: Option<ClosedTrustReview>,
    pub(crate) last_destination: Option<String>,
}

impl UploadsUi {
    pub(super) fn new() -> Self {
        Self {
            panel_open: false,
            presets: PresetFile::default(),
            closed_trust_review: None,
            last_destination: None,
        }
    }
}
