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
