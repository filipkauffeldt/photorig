use photorig_transfer::{DestinationPreset, JobId};

use super::Uploads;
use crate::upload::retry_settings::{JobSettings, take_the_presets_connection_settings};

impl Uploads {
    pub(super) fn take_the_presets_current_settings(
        &mut self,
        job: JobId,
        presets: &[DestinationPreset],
    ) -> Result<(), String> {
        let name = if let Some(photo) = self.unplanned.get_mut(&job) {
            let target = &mut photo.target;
            let settings = JobSettings {
                preset_id: &mut target.preset_id,
                destination_name: &mut target.destination_name,
                destination: &mut target.destination,
                has_sent_bytes: false,
            };
            take_the_presets_connection_settings(settings, presets)?;
            &target.destination_name
        } else if let Some(recipe) = self.recipes.get_mut(&job) {
            let upload = &mut recipe.upload;
            let settings = JobSettings {
                preset_id: &mut upload.preset_id,
                destination_name: &mut upload.destination_name,
                destination: &mut upload.job.destination,
                has_sent_bytes: recipe.send_history.has_sent_bytes,
            };
            take_the_presets_connection_settings(settings, presets)?;
            &upload.destination_name
        } else {
            return Ok(());
        };
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.destination_name.clone_from(name);
        }
        Ok(())
    }
}
