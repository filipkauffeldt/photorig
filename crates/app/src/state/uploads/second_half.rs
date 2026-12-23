use std::path::{Path, PathBuf};

use photorig_transfer::JobId;

use super::preparing::RefusedPreparation;
use super::{QueuedUpload, SendHistory, UploadJobView, UploadPhase, Uploads};
use crate::metadata::SaveCheck;
use crate::send::Stage;
use crate::upload::marks_file::KeptMark;
use crate::upload::work::PhotoToPlan;

#[derive(Clone, Copy)]
pub(crate) struct PresetKey<'a> {
    pub(crate) id: &'a str,
    pub(crate) name: &'a str,
}

impl PresetKey<'_> {
    fn is_meant_by(self, id: Option<&str>, name: &str) -> bool {
        id == Some(self.id) || name == self.name
    }
}

#[derive(Debug, Clone)]
pub(crate) struct HeldJob {
    pub(crate) job: JobId,
    pub(crate) source: PathBuf,
    pub(crate) is_sidecar: bool,
    pub(crate) stage: Stage,
    pub(crate) remote_file_name: String,
    pub(crate) template_sequence: Option<u64>,
    pub(crate) failure: Option<String>,
}

pub(crate) enum AlreadyTaken {
    No,
    // Canceled, or without its file: nothing more is sent.
    Stopped,
    // The destination has a send of it that is still to be planned.
    NotPlanned(JobId),
    Yes { held: Vec<HeldJob>, was_sent: bool },
}

impl Uploads {
    pub(crate) fn already_taken(&self, photo: &Path, preset: PresetKey) -> AlreadyTaken {
        debug_assert_eq!(
            self.jobs_by_photo.of(photo).len(),
            (self.recipes.values())
                .filter(|recipe| recipe.upload.photo == photo)
                .count(),
            "every job is listed under its photo"
        );
        let mut held = Vec::new();
        for &job in self.jobs_by_photo.of(photo) {
            let (Some(view), Some(recipe)) = (self.view_of(job), self.recipes.get(&job)) else {
                continue;
            };
            let upload = &recipe.upload;
            let is_of_the_preset =
                preset.is_meant_by(upload.preset_id.as_deref(), &upload.destination_name);
            if !is_of_the_preset {
                continue;
            }
            let stage = match view.phase {
                UploadPhase::Canceled | UploadPhase::Unsendable => return AlreadyTaken::Stopped,
                UploadPhase::Succeeded | UploadPhase::Skipped => Stage::Gone,
                UploadPhase::Failed => Stage::Failed,
                UploadPhase::Preparing
                | UploadPhase::Queued
                | UploadPhase::Sending
                | UploadPhase::Retrying(_)
                | UploadPhase::Waiting => Stage::Movable,
            };
            held.push(HeldJob {
                job: view.job,
                source: upload.planned.source.clone(),
                is_sidecar: upload.planned.is_sidecar(),
                stage,
                remote_file_name: upload.planned.remote_file_name.clone(),
                template_sequence: upload.planned.template_sequence(),
                failure: view.failure.clone(),
            });
        }
        let was_sent = self.marks.sends_newest_first(photo).any(|attempt| {
            let went_there =
                (attempt.details.as_ref()).is_some_and(|sent| &*sent.destination == preset.name);
            attempt.outcome == KeptMark::Sent && went_there
        });
        if !held.is_empty() {
            return AlreadyTaken::Yes { held, was_sent };
        }
        let not_planned = (self.preparations.rows_to_plan()).find(|(_, to_plan)| {
            let target = &to_plan.target;
            to_plan.joined.is_none()
                && to_plan.record.path == photo
                && preset.is_meant_by(target.preset_id.as_deref(), &target.destination_name)
        });
        match not_planned {
            Some((job, _)) => AlreadyTaken::NotPlanned(job),
            None if was_sent => AlreadyTaken::Yes { held, was_sent },
            None => AlreadyTaken::No,
        }
    }

    // A send that names the first file alone, from before the other landed, names the pair now.
    pub(crate) fn plan_again(
        &mut self,
        job: JobId,
        change: impl FnOnce(&mut PhotoToPlan),
        check: SaveCheck,
    ) {
        let sink = self.sink();
        if let Err(reason) = self.preparations.plan_again(job, change, check, sink)
            && let Some(photo) = self.preparations.planning_of(job).cloned()
        {
            self.keep_unplanned(job, photo, &reason);
        }
    }

    // Planned without a row of its own: what is listed changes only once the plan is known.
    pub(crate) fn plan_second_half(
        &mut self,
        photo: PhotoToPlan,
        check: SaveCheck,
    ) -> Result<(), String> {
        let placeholder = self.queue.reserve_job_id();
        let sink = self.sink();
        (self.preparations).start_planning(placeholder, photo, check, sink)
    }

    // `false` leaves the job as it is: it is going out, or has arrived.
    pub(crate) fn withdraw(&mut self, job: JobId) -> bool {
        self.queue.withdraw_if_nothing_has_arrived(job)
    }

    // The new jobs are listed where the first of the dropped ones was, or after `beside`.
    pub(crate) fn take_the_place_of(
        &mut self,
        dropped: &[JobId],
        beside: Option<JobId>,
        uploads: Vec<(QueuedUpload, Option<String>)>,
    ) -> Vec<RefusedPreparation> {
        let is_dropped = |view: &UploadJobView| dropped.contains(&view.job);
        let row = (self.jobs.iter().position(is_dropped)).or_else(|| {
            let after = self.jobs.iter().position(|view| Some(view.job) == beside);
            after.map(|row| row + 1)
        });
        let neighbour = dropped.first().copied().or(beside);
        let first_new_row = self.jobs.len();
        let mut refused = Vec::new();
        for (upload, failure) in uploads {
            match failure {
                Some(failure) => self.list_as_failed(upload, failure),
                None => refused.extend(self.start_planned_file(upload)),
            }
        }
        let new_rows: Vec<UploadJobView> = self.jobs.drain(first_new_row..).collect();
        if let Some(neighbour) = neighbour {
            for view in &new_rows {
                self.saved_queue.list_beside(view.job, neighbour);
            }
        }
        let row = row.unwrap_or(self.jobs.len());
        self.jobs.splice(row..row, new_rows);
        for &job in dropped {
            self.remove_the_job(job);
        }
        self.jobs_revision += 1;
        self.saved_queue.note_a_change();
        refused
    }

    fn list_as_failed(&mut self, upload: QueuedUpload, failure: String) {
        let job_id = self.queue.reserve_job_id();
        self.queue.restore_failed(job_id, upload.job.clone());
        let send_history = SendHistory::default();
        self.register(
            job_id,
            upload,
            UploadPhase::Failed,
            Some(failure),
            send_history,
        );
    }

    fn remove_the_job(&mut self, job: JobId) {
        self.preparations.forget(job);
        self.forget_temporary_file(job);
        self.pending_copies.remove(&job);
        if let Some(recipe) = self.recipes.remove(&job) {
            self.jobs_by_photo.remove(&recipe.upload.photo, job);
        }
        self.handed_to_the_queue.remove(&job);
        self.held_in_the_queue.remove(&job);
        self.without_a_file.remove(&job);
        self.jobs.retain(|view| view.job != job);
    }
}
