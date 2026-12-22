use photorig_transfer::{DestinationPreset, PresetFile};

use super::UploadsUi;

impl UploadsUi {
    pub(crate) fn presets(&self) -> &PresetFile {
        &self.presets
    }

    pub(in crate::state) fn replace_presets(&mut self, presets: PresetFile) {
        self.presets = presets;
    }

    pub(in crate::state) fn save_preset(&mut self, preset: DestinationPreset) {
        if preset.default_destination {
            for existing in &mut self.presets.presets {
                existing.default_destination = false;
            }
        }
        self.presets.upsert(preset);
    }

    // False for a destination that is not saved yet.
    pub(in crate::state) fn names_another_host(&self, preset: &DestinationPreset) -> bool {
        let host_of = |preset: &DestinationPreset| {
            let resolved = preset.resolve().ok()?;
            Some(resolved.host.to_ascii_lowercase())
        };
        let saved = self.presets.presets.iter();
        saved
            .filter(|saved| saved.keychain_account() == preset.id)
            .any(|saved| host_of(saved) != host_of(preset))
    }

    pub(in crate::state) fn remove_preset_at(
        &mut self,
        position: usize,
    ) -> Option<DestinationPreset> {
        if position >= self.presets.presets.len() {
            return None;
        }
        Some(self.presets.presets.remove(position))
    }

    pub(in crate::state) fn repin_saved_preset(
        &mut self,
        saved_name: &str,
        pinned_host: &str,
        pinned_certificate: Option<&str>,
    ) -> bool {
        let Some(saved) = self.presets.find(saved_name) else {
            return false;
        };
        if saved.host != pinned_host && pinned_certificate.is_some() {
            return false;
        }
        let repinned = DestinationPreset {
            pinned_certificate: pinned_certificate.map(str::to_owned),
            ..saved.clone()
        };
        self.presets.upsert(repinned);
        true
    }
}
