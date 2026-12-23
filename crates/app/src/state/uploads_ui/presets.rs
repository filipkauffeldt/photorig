use photorig_transfer::{DestinationPreset, PresetFile};

use super::UploadsUi;
use crate::send::SendOptions;

impl UploadsUi {
    pub(crate) fn presets(&self) -> &PresetFile {
        &self.presets
    }

    pub(crate) fn send_options_for(&self, destination: Option<&str>) -> SendOptions {
        destination
            .and_then(|name| self.presets.find(name))
            .and_then(|preset| self.send_options.get(&preset.id))
            .cloned()
            .unwrap_or_default()
    }

    pub(in crate::state) fn restore_destinations(
        &mut self,
        destinations: Vec<(DestinationPreset, SendOptions)>,
    ) {
        for (preset, options) in destinations {
            self.send_options.insert(preset.id.clone(), options);
            self.presets.presets.push(preset);
        }
    }

    pub(in crate::state) fn save_preset(
        &mut self,
        preset: DestinationPreset,
        options: SendOptions,
    ) {
        if preset.default_destination {
            for existing in &mut self.presets.presets {
                existing.default_destination = false;
            }
        }
        self.send_options.insert(preset.id.clone(), options);
        self.presets.upsert(preset);
    }

    pub(in crate::state) fn keep_send_options(
        &mut self,
        destination: &str,
        options: &SendOptions,
    ) -> Option<String> {
        let id = self.presets.find(destination)?.id.clone();
        let had = self.send_options.insert(id.clone(), options.clone());
        (had.as_ref() != Some(options)).then_some(id)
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

    pub(in crate::state) fn remove_preset(&mut self, id: &str) {
        self.presets.presets.retain(|preset| preset.id != id);
        self.send_options.remove(id);
    }

    pub(in crate::state) fn pin_certificate(&mut self, id: &str, certificate: Option<String>) {
        let mut saved = self.presets.presets.iter();
        let Some(saved) = saved.find(|saved| saved.id == id) else {
            return;
        };
        let repinned = DestinationPreset {
            pinned_certificate: certificate,
            ..saved.clone()
        };
        self.presets.upsert(repinned);
    }
}
