use photorig_transfer::DestinationPreset;

use super::State;
use crate::send::SendOptions;
use crate::settings::Settings;

impl State {
    pub(crate) fn send_to_default_destination(&mut self) -> bool {
        if self.browsing.focused_index().is_none() {
            return false;
        }
        let Some(preset) = self.default_preset().cloned() else {
            return self.open_upload_dialog();
        };
        let options = self.settings.saved_upload_options(Some(&preset.name));
        match preset.resolve() {
            Ok(destination) => self.send_selection(
                destination,
                &preset.name,
                options,
                preset.include_xmp_sidecar,
            ),
            Err(error) => self.notices.report_problem("Cannot send", &error),
        }
        true
    }

    pub(crate) fn choose_upload_destination(&mut self, name: &str) {
        let options = self.settings.saved_upload_options(Some(name));
        if let Some(dialog) = self.overlay.upload_dialog_mut() {
            dialog.destination = Some(name.to_owned());
            dialog.use_options(&options);
        }
    }

    pub(crate) fn default_destination_name(&self) -> Option<String> {
        self.default_preset().map(|preset| preset.name.clone())
    }

    fn default_preset(&self) -> Option<&DestinationPreset> {
        let presets = self.uploads_ui.presets();
        let marked_default = presets
            .presets
            .iter()
            .find(|preset| preset.default_destination);
        let last_used = self
            .settings
            .uploads
            .last_destination
            .as_deref()
            .and_then(|name| presets.find(name));
        marked_default.or(last_used).or(presets.presets.first())
    }

    pub(crate) fn toggle_preset_default(&mut self) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.default_destination = !draft.default_destination;
        }
    }
}

impl Settings {
    pub(crate) fn saved_upload_options(&self, destination: Option<&str>) -> SendOptions {
        destination
            .and_then(|name| self.uploads.options.get(name))
            .cloned()
            .unwrap_or_default()
    }
}
