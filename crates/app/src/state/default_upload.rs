use cull_transfer::DestinationPreset;

use super::State;
use crate::settings::SavedUploadOptions;

impl State {
    pub(crate) fn send_to_default_destination(&mut self) -> bool {
        if self.focused_index().is_none() {
            return false;
        }
        let Some(preset) = self.default_preset().cloned() else {
            return self.open_upload_dialog();
        };
        let options = self.saved_upload_options(Some(&preset.name));
        let pair_file = self.settings.uploads.pair_file;
        match preset.resolve() {
            Ok(destination) => self.send_selection(
                destination,
                &preset.name,
                pair_file,
                options.rename(),
                options.resize_long_edge,
                preset.include_xmp_sidecar,
            ),
            Err(error) => self.report_problem("Cannot send", &error),
        }
        true
    }

    pub(crate) fn choose_upload_destination(&mut self, name: &str) {
        let options = self.saved_upload_options(Some(name));
        self.upload_dialog.destination = Some(name.to_owned());
        self.upload_dialog.use_options(&options);
    }

    pub(crate) fn default_destination_name(&self) -> Option<String> {
        self.default_preset().map(|preset| preset.name.clone())
    }

    pub(crate) fn saved_upload_options(&self, destination: Option<&str>) -> SavedUploadOptions {
        destination
            .and_then(|name| self.settings.uploads.options.get(name))
            .cloned()
            .unwrap_or_default()
    }

    fn default_preset(&self) -> Option<&DestinationPreset> {
        let presets = &self.upload_presets;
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
        let draft = &mut self.settings_window.upload.draft;
        draft.default_destination = !draft.default_destination;
    }
}
