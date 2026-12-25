use std::sync::Arc;

use photorig_core::ImageRecord;
use photorig_meta::{Crop, PhotoMetadata};
use photorig_transfer::{DestinationPreset, JobId};

use super::State;
use super::upload_commands::queued_upload_of;
use super::uploads::{AlreadyTaken, HeldJob, PresetKey};
use crate::held_crop::HeldCrop;
use crate::library;
use crate::metadata::Marks;
use crate::problem::Problem;
use crate::send::{Held, SecondHalf, SendOptions, photo_files_to_send};
use crate::upload::work::{Joined, PhotoToPlan, PlannedPhoto, UploadTarget};

impl State {
    // The other file of a shot has landed: what auto-send already took of it gets the rest.
    pub(super) fn auto_send_the_second_half(
        &mut self,
        first_half: ImageRecord,
        lone_half: Option<usize>,
        pair: &ImageRecord,
        of_the_pair: Option<&PhotoMetadata>,
        camera_crop: Option<Crop>,
    ) {
        if self.uploads.marks.mark_of(&pair.path).is_none() {
            return;
        }
        let listed = lone_half.and_then(|index| self.photos.record(index));
        let tagged = (of_the_pair.map(|metadata| Marks::of(metadata).tagged))
            .or_else(|| listed.map(|record| record.tagged));
        if tagged == Some(false) {
            return;
        }
        let listed_photo = listed.map(|record| record.id);
        let to_plan = JoinedShot {
            fields: (of_the_pair.map(|metadata| metadata.fields.clone()))
                .or_else(|| self.metadata.fields(listed_photo?).cloned()),
            crop: HeldCrop {
                stated: (of_the_pair.map(|metadata| metadata.crop))
                    .or_else(|| Some(self.photos.held_crop_of(lone_half?).stated))
                    .unwrap_or_default(),
                camera: camera_crop,
            },
            orientation: (lone_half.map(|index| self.photos.orientation_of(index)))
                .unwrap_or(pair.orientation),
            first_half,
            pair: pair.clone(),
            tagged,
        };
        for preset in self.auto_send_presets() {
            self.send_the_second_half_to(&preset, &to_plan);
        }
    }

    fn send_the_second_half_to(&mut self, preset: &DestinationPreset, shot: &JoinedShot) {
        let options = self.uploads_ui.send_options_for(Some(&preset.name));
        match (self.uploads).already_taken(&shot.pair.path, preset_key(preset)) {
            AlreadyTaken::No | AlreadyTaken::Stopped => {}
            AlreadyTaken::NotPlanned(job) => self.plan_the_pair_instead(job, preset, options, shot),
            AlreadyTaken::Yes { held, .. } => {
                if held.is_empty() && !brings_a_new_file(shot, &options) {
                    return;
                }
                self.plan_the_second_half(preset, options, &held, shot);
            }
        }
    }

    fn plan_the_pair_instead(
        &mut self,
        job: JobId,
        preset: &DestinationPreset,
        options: SendOptions,
        shot: &JoinedShot,
    ) {
        let check = self.metadata.retry_unsaved_then_check();
        let include_sidecar = preset.include_xmp_sidecar;
        let change = |photo: &mut PhotoToPlan| {
            photo.record = shot.pair.clone();
            photo.sent_as = None;
            photo.fields_in_memory = shot.fields.clone();
            photo.orientation = shot.orientation;
            photo.crop = shot.crop;
            photo.options = Arc::new(options);
            photo.include_sidecar = include_sidecar;
        };
        self.uploads.plan_again(job, change, check);
    }

    fn plan_the_second_half(
        &mut self,
        preset: &DestinationPreset,
        options: SendOptions,
        held: &[HeldJob],
        shot: &JoinedShot,
    ) {
        let destination = match preset.resolve() {
            Ok(destination) => destination,
            Err(error) => return self.notices.report_problem("Auto-send", &error),
        };
        let picture = held.iter().find(|held| !held.is_sidecar);
        let sequence = (held.iter().find_map(|held| held.template_sequence))
            .and_then(|sequence| u32::try_from(sequence).ok())
            .unwrap_or(options.next_sequence);
        // The name the first file got is gone with its job: this one takes a number of its own.
        let counts_a_new_number = picture.is_none() && options.rename_template.contains("{seq");
        if counts_a_new_number {
            self.remember_next_sequence(&preset.name, options.next_sequence, 1);
        }
        let to_plan = PhotoToPlan {
            record: shot.pair.clone(),
            fields_in_memory: shot.fields.clone(),
            orientation: shot.orientation,
            crop: shot.crop,
            sequence,
            include_sidecar: preset.include_xmp_sidecar,
            codes: self.metadata_tools.codes().shared_set(),
            target: UploadTarget {
                destination,
                destination_name: preset.name.clone(),
                preset_id: Some(preset.keychain_account().to_owned()),
                if_exists: options.if_exists,
                log_folder: options.upload_log_folder.clone(),
            },
            sent_as: None,
            joined: Some(Box::new(Joined {
                first_half: shot.first_half.clone(),
                stem_already_taken: picture.map(|held| stem_of(&held.remote_file_name)),
                tagged: shot.tagged,
            })),
            options: Arc::new(options),
        };
        let check = self.metadata.retry_unsaved_then_check();
        match self.uploads.plan_second_half(to_plan, check) {
            Ok(()) => self.uploads.marks.mark_sending(shot.pair.path.clone()),
            Err(reason) => self.report_auto_send_failure(&shot.pair, &reason),
        }
    }

    pub(super) fn add_the_second_half(&mut self, planned: PlannedPhoto) {
        let PlannedPhoto {
            placeholder,
            photo,
            files,
            target,
            copy_folder,
            joined,
            ..
        } = planned;
        let Some(joined) = joined else {
            return;
        };
        if !self.uploads.preparations.finish_planning(placeholder) {
            return;
        }
        self.uploads.marks.clear_sending_mark(&photo);
        let is_tagged = (self.photos.index_of_path(&photo))
            .and_then(|index| self.photos.record(index))
            .map_or(joined.tagged, |record| record.tagged);
        let still_auto_sends = self
            .auto_send_presets()
            .iter()
            .any(|preset| target.preset_id.as_deref() == Some(preset.keychain_account()));
        if !is_tagged || !still_auto_sends {
            return;
        }
        let preset = PresetKey {
            id: target.preset_id.as_deref().unwrap_or_default(),
            name: &target.destination_name,
        };
        let AlreadyTaken::Yes { held, was_sent } = self.uploads.already_taken(&photo, preset)
        else {
            return;
        };
        let jobs = (held.iter())
            .map(|held| Held {
                source: &held.source,
                is_sidecar: held.is_sidecar,
                stage: held.stage,
            })
            .collect();
        let change = SecondHalf {
            pair_plan: files,
            first_half_alone_plan: &joined.first_half_alone,
            held: jobs,
            was_sent,
            saves_as_jpeg: joined.saves_as_jpeg,
            voice_memo: joined.voice_memo.as_deref(),
        }
        .change_after_withdrawing(|position| self.uploads.withdraw(held[position].job));
        let dropped: Vec<JobId> = (change.drop.iter())
            .map(|&position| held[position].job)
            .collect();
        let failure = (change.drop.iter())
            .find_map(|&position| held[position].failure.clone())
            .filter(|_| change.stays_failed);
        let uploads: Vec<_> = (change.add.into_iter())
            .map(|file| {
                let failure = failure.clone().filter(|_| !file.is_sidecar());
                let upload = queued_upload_of(&photo, &target, copy_folder.clone(), file);
                (upload, failure)
            })
            .collect();
        if dropped.is_empty() && uploads.is_empty() {
            return;
        }
        let is_still_going = uploads.iter().any(|(_, failure)| failure.is_none());
        let beside = held.last().map(|held| held.job);
        let refused = (self.uploads).take_the_place_of(&dropped, beside, uploads);
        if is_still_going {
            self.uploads.marks.mark_sending(photo.clone());
        }
        for refused in refused {
            self.report_auto_send_failure_of(&refused.file_name, &refused.reason);
        }
    }

    pub(super) fn report_the_unplanned_second_half(
        &mut self,
        placeholder: JobId,
        photo: &PhotoToPlan,
        reason: &str,
    ) {
        self.uploads.preparations.finish_planning(placeholder);
        self.uploads.marks.clear_sending_mark(&photo.record.path);
        self.report_auto_send_failure(&photo.record, reason);
    }

    fn report_auto_send_failure(&mut self, record: &ImageRecord, reason: &str) {
        self.report_auto_send_failure_of(&library::file_name(&record.path), reason);
    }

    fn report_auto_send_failure_of(&mut self, file_name: &str, reason: &str) {
        let problem = Problem::new("Auto-send", format!("{file_name}: {reason}"));
        self.notices.show_failure(problem);
    }
}

struct JoinedShot {
    first_half: ImageRecord,
    pair: ImageRecord,
    fields: Option<photorig_core::MetadataFields>,
    crop: HeldCrop,
    orientation: photorig_core::Orientation,
    tagged: Option<bool>,
}

fn preset_key(preset: &DestinationPreset) -> PresetKey<'_> {
    PresetKey {
        id: preset.keychain_account(),
        name: &preset.name,
    }
}

fn brings_a_new_file(shot: &JoinedShot, options: &SendOptions) -> bool {
    let brings_the_voice_memo =
        options.voice_memos && shot.pair.voice_memo != shot.first_half.voice_memo;
    let took = photo_files_to_send(&shot.first_half, options);
    let wants_another = !options.saves_as_jpeg()
        && (photo_files_to_send(&shot.pair, options).iter()).any(|file| !took.contains(file));
    brings_the_voice_memo || wants_another
}

fn stem_of(file_name: &str) -> String {
    std::path::Path::new(file_name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}
