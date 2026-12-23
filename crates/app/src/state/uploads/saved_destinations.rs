use photorig_transfer::{DestinationPreset, JobId, UploadQueue};

use super::{QueuedUpload, Uploads};
use crate::upload::retry_settings::{
    JobSettings, preset_the_job_was_sent_with, take_the_presets_connection_settings,
};

// The destinations as they are saved now, which may have moved since a job was made.
#[derive(Default)]
pub(super) struct SavedDestinations(Vec<DestinationPreset>);

impl SavedDestinations {
    pub(super) fn tell_where_it_points(
        &self,
        queue: &UploadQueue,
        job_id: JobId,
        upload: &QueuedUpload,
    ) {
        let sent_with = preset_the_job_was_sent_with(
            upload.preset_id.as_deref(),
            &upload.destination_name,
            &upload.job.destination.credential,
            &self.0,
        );
        let current = sent_with.and_then(|preset| Some((preset, preset.resolve().ok()?)));
        if let Some((preset, current)) = current {
            queue.destination_names_host(job_id, &preset.name, &current.host);
        }
    }
}

impl Uploads {
    // Before a changed password is stored: a job still signing in would read it.
    pub(crate) fn follow_the_destinations(&mut self, presets: &[DestinationPreset]) {
        self.saved_destinations = SavedDestinations(presets.to_vec());
        for (job_id, recipe) in &self.recipes {
            (self.saved_destinations).tell_where_it_points(&self.queue, *job_id, &recipe.upload);
        }
    }

    pub(super) fn take_the_presets_current_settings(
        &mut self,
        job: JobId,
        presets: &[DestinationPreset],
    ) -> Result<(), String> {
        let name = if let Some(photo) = self.preparations.unplanned_photo_mut(job) {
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
