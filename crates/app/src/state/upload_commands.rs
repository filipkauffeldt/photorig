use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Local;
use photorig_core::ImageRecord;
use photorig_transfer::{
    AuthMethod, Credential, DestinationPreset, JobId, KeyPassphrase, Protocol, ResolvedDestination,
    TransferError, UploadEvent, UploadJob,
};
use rune::Tx;
use rune_kit::NumberFieldState;

use super::uploads::{FailedUpload, Uploads};
use super::{DialogPlace, Notices, State};
use crate::error::describe;
use crate::library;
use crate::metadata::SaveCheck;
use crate::problem::Problem;
use crate::send::{
    LogLine, PlannedFile, SendOptions, append_to_upload_log, format_log_line, result_of,
};
use crate::settings::PairFile;
use crate::state::{
    BatchJobHandle, CanceledPreparation, ConnectionTest, JobProgress, QueuedUpload,
};
use crate::upload::connection_test::{TestOutcome, failure_problem, run_connection_test};
use crate::upload::marks_file::KeptMark;
use crate::upload::work::{
    ExportEntry, ExportRequest, PhotoToPlan, PlannedPhoto, UploadTarget, WorkNotice, run_export,
};
use crate::view_text::counted;

const UNREADABLE_PRESETS: &str = "Upload destinations could not be read";
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

fn upload_failure(file_name: &str, reason: &str) -> Problem {
    Problem::new("Upload failed", format!("{file_name}: {reason}"))
}

impl State {
    pub(crate) fn apply_upload_events(&mut self, transaction: &mut Tx) -> bool {
        let notices = self.uploads.take_notices();
        let changed = !notices.is_empty();
        for notice in notices {
            self.apply_upload_notice(notice, transaction);
        }
        if changed {
            self.uploads.find_the_waiting_photos();
            self.refresh_after_upload_change(transaction);
            self.drop_quit_confirmation_once_work_ends();
        }
        self.uploads.clear_failed_uploads_if_the_queue_is_empty();
        self.uploads.save_the_queue_if_changed();
        changed
    }

    fn report_upload_failure(&mut self, file_name: &str, reason: &str) {
        self.notices.log_problem(&upload_failure(file_name, reason));
        self.uploads
            .remember_failed_upload(file_name.to_owned(), reason.to_owned());
        let problem = upload_failures_problem(self.uploads.failed_uploads());
        self.notices.show_failure_without_logging(problem);
    }

    fn refresh_after_upload_change(&mut self, transaction: &mut Tx) {
        if self.browsing.filter().filters_sent() {
            self.refresh_order(transaction);
        } else if !self.settings.saved_filters.is_empty() {
            self.refresh_counts();
        }
    }

    fn apply_upload_notice(&mut self, notice: WorkNotice, transaction: &mut Tx) {
        match notice {
            WorkNotice::Queue(event) => self.apply_queue_event(&event),
            WorkNotice::Planned(planned) => self.start_planned_photo(*planned),
            WorkNotice::Prepared(prepared) => {
                let photo = prepared.photo.clone();
                if self.uploads.enqueue_prepared(*prepared).is_some() {
                    self.uploads.marks.mark_sending(photo);
                }
            }
            WorkNotice::PlanFailed {
                placeholder,
                photo,
                reason,
                ..
            } => {
                if !self
                    .uploads
                    .preparations
                    .is_waiting_to_be_prepared(placeholder)
                {
                    return;
                }
                let path = photo.record.path.clone();
                let target = photo.target.clone();
                self.uploads.keep_unplanned(placeholder, *photo, &reason);
                self.report_unprepared(path.clone(), &library::file_name(&path), &target, &reason);
            }
            WorkNotice::PrepareFailed {
                photo,
                file_name,
                reason,
                target,
                job,
                ..
            } => {
                if !self.uploads.preparations.is_waiting_to_be_prepared(job) {
                    return;
                }
                self.uploads.fail_while_waiting(job, &reason);
                self.report_unprepared(photo, &file_name, &target, &reason);
            }
            WorkNotice::ConnectionTested { preset, outcome } => {
                self.record_connection_test(preset, outcome);
            }
            WorkNotice::CopyFailed { file_name, reason } => {
                self.notices.show_failure(Problem::new(
                    "Sent copy not saved",
                    format!("{file_name}: {reason}"),
                ));
            }
            WorkNotice::Exported { file_count, noun } => {
                self.notices
                    .show_message(exported_message(file_count, noun));
            }
            WorkNotice::ExportCancelled { file_count, noun } => {
                self.notices
                    .show_message(export_stopped_message(file_count, noun));
            }
            WorkNotice::ExportFailed { reason } => {
                self.notices
                    .show_failure(Problem::new("Export failed", reason));
            }
            WorkNotice::QueueNotSaved(failure) => {
                self.report_the_unsaved_upload_queue(&failure);
            }
        }
        transaction.instant();
    }

    fn apply_queue_event(&mut self, event: &UploadEvent) {
        if !self.uploads.apply(event) {
            return;
        }
        self.log_the_result_of(event);
        let (job, outcome) = match event {
            UploadEvent::Succeeded { job, .. } => {
                self.uploads.save_the_copy_of_a_sent_file(*job);
                (*job, Some(KeptMark::Sent))
            }
            UploadEvent::Skipped { job, .. } => {
                self.uploads.forget_the_copy_of_a_skipped_file(*job);
                (*job, Some(KeptMark::Sent))
            }
            UploadEvent::Failed {
                job,
                file_name,
                reason,
                trust_problem,
                ..
            } => {
                if trust_problem.is_some() {
                    self.review_the_destination_of(*job);
                } else if !self.uploads.has_lost_its_file(*job) {
                    self.report_upload_failure(file_name, reason);
                }
                (*job, Some(KeptMark::Failed))
            }
            UploadEvent::Canceled { job, .. } => (*job, None),
            _ => return,
        };
        match outcome {
            None => self.uploads.clear_sending_mark_of(job),
            Some(outcome) => self.uploads.record_the_send_of(job, outcome),
        }
        if outcome == Some(KeptMark::Sent) {
            self.uploads.record_sent(job);
            self.uploads.clear_failed_uploads();
        }
    }

    fn log_the_result_of(&mut self, event: &UploadEvent) {
        let job = crate::state::uploads::event_job(event);
        let Some(view) = self.uploads.view_of(job) else {
            return;
        };
        let Some(result) = result_of(event, &view.file_name) else {
            return;
        };
        let folder = self.uploads.log_folder_of(job).map(Path::to_owned);
        let (destination, name) = (view.destination_name.clone(), view.file_name.clone());
        self.write_upload_log_line(folder.as_deref(), &destination, &name, &result);
    }

    fn write_upload_log_line(
        &mut self,
        folder: Option<&Path>,
        destination: &str,
        name: &str,
        result: &str,
    ) {
        let Some(folder) = folder else {
            return;
        };
        let line = format_log_line(&LogLine {
            time: Local::now().naive_local(),
            destination,
            name,
            result,
        });
        if let Err(failure) = append_to_upload_log(folder, &line) {
            self.notices
                .show_failure(Problem::new("Upload log not written", failure.to_string()));
        }
    }

    fn review_the_destination_of(&mut self, job: JobId) {
        let destination_name = self
            .uploads
            .jobs()
            .iter()
            .find(|view| view.job == job)
            .map(|view| view.destination_name.clone());
        if let Some(name) = destination_name {
            self.review_untrusted_destination(&name);
        }
    }

    pub(crate) fn send_from_upload_dialog(&mut self) {
        let Some(dialog) = self.overlay.upload_dialog() else {
            return;
        };
        let Some(preset_name) = dialog.destination.clone() else {
            return;
        };
        let options = dialog.options.to_options();
        self.close_every_dialog();
        self.uploads_ui.last_destination = Some(preset_name.clone());
        self.save_last_destination();
        self.settings
            .uploads
            .options
            .insert(preset_name.clone(), options.clone());
        self.save_settings();
        let Some(preset) = self.uploads_ui.presets().find(&preset_name).cloned() else {
            return;
        };
        match preset.resolve() {
            Ok(destination) => self.send_selection(
                destination,
                &preset_name,
                options,
                preset.include_xmp_sidecar,
            ),
            Err(error) => self.notices.report_problem("Cannot send", &error),
        }
    }

    pub(super) fn auto_send_newly_tagged(&mut self, targets: &[usize]) {
        let auto_send: Vec<DestinationPreset> = self
            .uploads_ui
            .presets()
            .presets
            .iter()
            .filter(|preset| preset.auto_send_tagged)
            .cloned()
            .collect();
        let newly_tagged: Vec<usize> = targets
            .iter()
            .copied()
            .filter(|&index| {
                self.photos
                    .record(index)
                    .is_some_and(|record| record.tagged)
            })
            .collect();
        if auto_send.is_empty() || newly_tagged.is_empty() {
            return;
        }
        for preset in auto_send {
            let name = preset.name.clone();
            let options = self.settings.saved_upload_options(Some(&name));
            match preset.resolve() {
                Ok(destination) => {
                    self.send_selection(destination, &name, options, preset.include_xmp_sidecar)
                }
                Err(error) => self.notices.report_problem("Auto-send", &error),
            }
        }
    }

    pub(crate) fn send_selection(
        &mut self,
        destination: ResolvedDestination,
        destination_name: &str,
        options: SendOptions,
        include_sidecar: bool,
    ) {
        let preset = self.uploads_ui.presets().find(destination_name);
        let target = UploadTarget {
            destination,
            destination_name: destination_name.to_owned(),
            preset_id: preset.map(|preset| preset.keychain_account().to_owned()),
            if_exists: options.if_exists,
            log_folder: options.upload_log_folder.clone(),
        };
        self.reload_code_tables();
        let codes = Arc::new(self.metadata_tools.codes().set().clone());
        let photos = self.browsing.action_targets();
        let options = Arc::new(options);
        let check = self.metadata.retry_unsaved_then_check();
        for (position, &photo) in photos.iter().enumerate() {
            let sequence = options.next_sequence.saturating_add(position as u32);
            let photo_send = PhotoSend {
                photo,
                sequence,
                options: &options,
                target: &target,
                include_sidecar,
                codes: &codes,
                check: &check,
            };
            self.send_photo(&photo_send);
        }
        self.remember_next_sequence(destination_name, options.next_sequence, photos.len());
        self.uploads.save_the_queue_if_changed();
    }

    fn send_photo(&mut self, send: &PhotoSend) {
        let Some(record) = self.photos.record(send.photo).cloned() else {
            return;
        };
        let photo = record.path.clone();
        let to_plan = PhotoToPlan {
            fields_in_memory: self.metadata.fields(record.id).cloned(),
            record,
            orientation: self.photos.orientation_of(send.photo),
            crop: self.photos.crop_of(send.photo),
            options: send.options.clone(),
            sequence: send.sequence,
            include_sidecar: send.include_sidecar,
            codes: send.codes.clone(),
            target: send.target.clone(),
            sent_as: None,
        };
        match self.uploads.plan_photo(to_plan, send.check.clone()) {
            Ok(()) => self.uploads.marks.mark_sending(photo),
            Err(reason) => {
                let destination = &send.target.destination_name;
                (self.uploads)
                    .marks
                    .record_send(photo.clone(), KeptMark::Failed, destination);
                (self.notices).show_failure(upload_failure(&library::file_name(&photo), &reason));
            }
        }
    }

    fn report_unprepared(
        &mut self,
        photo: PathBuf,
        file_name: &str,
        target: &UploadTarget,
        reason: &str,
    ) {
        (self.uploads)
            .marks
            .record_send(photo, KeptMark::Failed, &target.destination_name);
        self.report_upload_failure(file_name, reason);
        self.write_upload_log_line(
            target.log_folder.as_deref(),
            &target.destination_name,
            file_name,
            &format!("failed: {reason}"),
        );
    }

    fn start_planned_photo(&mut self, planned: PlannedPhoto) {
        let PlannedPhoto {
            placeholder,
            photo,
            files,
            target,
            copy_folder,
            ..
        } = planned;
        let uploads = files
            .into_iter()
            .map(|file| queued_upload_of(&photo, &target, copy_folder.clone(), file))
            .collect();
        for refused in self.uploads.start_planned_files(placeholder, uploads) {
            let destination = &target.destination_name;
            (self.uploads)
                .marks
                .record_send(photo.clone(), KeptMark::Failed, destination);
            (self.notices).show_failure(upload_failure(&refused.file_name, &refused.reason));
        }
    }

    fn remember_next_sequence(&mut self, destination_name: &str, first: u32, sent: usize) {
        let next = first.saturating_add(sent as u32);
        let saved = self
            .settings
            .uploads
            .options
            .entry(destination_name.to_owned())
            .or_default();
        if saved.next_sequence != next {
            saved.next_sequence = next;
            self.save_settings();
        }
    }

    pub(crate) fn choose_export_folder(&mut self, transaction: &mut Tx) {
        self.ask_for_folder(
            DialogPlace::Folders,
            "Export",
            transaction,
            |state, folder, _| state.set_export_folder(folder),
        );
    }

    pub(crate) fn run_export(&mut self) {
        let Some(dialog) = self.overlay.export_dialog() else {
            return;
        };
        let Some(folder) = dialog.folder.clone() else {
            return;
        };
        let rename = template_of(&dialog.rename.text);
        let resize = dialog.resize.pixels();
        let convert_to_srgb = dialog.convert_to_srgb;
        let pair_file = PairFile::default();
        self.reload_code_tables();
        let codes = Arc::new(self.metadata_tools.codes().set().clone());
        let entries: Vec<ExportEntry> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|photo| {
                let record = self.photos.record(photo)?;
                Some(ExportEntry {
                    source: source_for_pair(record, pair_file),
                    record: record.clone(),
                    orientation: self.photos.orientation_of(photo),
                    rename: rename.clone(),
                    codes: codes.clone(),
                    resize,
                    convert_to_srgb,
                })
            })
            .collect();
        self.close_every_dialog();
        if entries.is_empty() {
            return;
        }
        let check = self.metadata.retry_unsaved_then_check();
        let request = ExportRequest {
            folder,
            entries,
            check,
        };
        let job = self.start_export_job(&request);
        let sink = self.uploads.sink();
        match std::thread::Builder::new()
            .name("export".into())
            .spawn(move || run_export(request, sink, job))
        {
            Ok(_) => {}
            Err(failure) => self.notices.show_failure(Problem::new(
                "Export failed",
                format!("cannot start the export: {failure}"),
            )),
        }
    }

    fn start_export_job(&mut self, request: &ExportRequest) -> BatchJobHandle {
        let progress = JobProgress::Determinate {
            done: 0,
            total: request.entries.len(),
        };
        let label = format!("Exporting to {}", library::file_name(&request.folder));
        self.batch_jobs.start(label, progress, true)
    }

    pub(crate) fn start_new_preset(&mut self) {
        self.show_in_the_preset_editor(super::PresetDraft::blank());
    }

    pub(crate) fn start_editing_preset(&mut self, position: usize) {
        let Some(preset) = self.uploads_ui.presets().presets.get(position).cloned() else {
            return;
        };
        let options = self.settings.saved_upload_options(Some(&preset.name));
        self.show_in_the_preset_editor(super::PresetDraft::editing(&preset, &options));
    }

    fn show_in_the_preset_editor(&mut self, draft: super::PresetDraft) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.upload.draft = draft;
            window.upload.editing = true;
        }
    }

    pub(crate) fn cancel_preset_draft(&mut self) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.upload.editing = false;
            window.upload.draft.forget_the_typed_secrets();
        }
    }

    pub(crate) fn set_preset_protocol(&mut self, protocol: Protocol) {
        if let Some(draft) = self.preset_draft_mut() {
            let port = port_after_switching_protocol(draft.port.as_i64(), draft.protocol, protocol);
            draft.port = NumberFieldState::new(port.map(f64::from));
            draft.protocol = protocol;
        }
    }

    pub(crate) fn set_preset_sign_in(&mut self, sign_in: super::SignInChoice) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.set_sign_in(sign_in);
        }
    }

    pub(crate) fn toggle_preset_passive_mode(&mut self) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.passive_mode = !draft.passive_mode;
        }
    }

    pub(crate) fn toggle_preset_auto_send(&mut self) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.auto_send_tagged = !draft.auto_send_tagged;
        }
    }

    pub(crate) fn toggle_preset_sidecar(&mut self) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.include_xmp_sidecar = !draft.include_xmp_sidecar;
        }
    }

    pub(crate) fn restore_the_upload_presets(&mut self) {
        match self.config.load_upload_presets() {
            Ok(presets) => {
                self.uploads.follow_the_destinations(&presets.presets);
                self.uploads_ui.replace_presets(presets);
            }
            Err(failure) => self.report_unreadable_upload_presets(&failure),
        }
    }

    fn report_unreadable_upload_presets(&mut self, failure: &photorig_transfer::TransferError) {
        let set_aside = match failure {
            photorig_transfer::TransferError::PresetFileInvalid { .. } => {
                self.config.set_aside_unreadable_upload_presets()
            }
            _ => None,
        };
        let detail = match set_aside {
            Some(Ok(bad)) => format!(
                "{}. The file was kept as {}.",
                describe(failure),
                photorig_core::path::display_path(&bad)
            ),
            Some(Err(_)) | None => describe(failure),
        };
        self.notices
            .show_failure(Problem::new(UNREADABLE_PRESETS, detail));
    }

    pub(crate) fn save_preset_draft(&mut self) {
        let Some(draft) = self.preset_draft().cloned() else {
            return;
        };
        let preset = preset_from_draft(&draft);
        if let Err(error) = preset.validate() {
            self.notices
                .show_failure(Problem::new("Preset not saved", error.to_string()));
            return;
        }
        let moves_the_saved_password =
            draft.password.text.is_empty() && self.uploads_ui.names_another_host(&preset);
        self.uploads_ui.save_preset(preset.clone());
        self.uploads
            .follow_the_destinations(&self.uploads_ui.presets().presets);
        store_draft_secret(&preset, &draft, &mut self.notices);
        if moves_the_saved_password {
            move_saved_password_to_the_new_host(&preset, &mut self.notices);
        }
        self.store_draft_options(&preset.name, &draft);
        if let Err(error) = self.config.save_upload_presets(self.uploads_ui.presets()) {
            self.notices
                .report_problem("Upload presets not saved", &error);
        }
        self.cancel_preset_draft();
    }

    fn store_draft_options(&mut self, preset_name: &str, draft: &super::PresetDraft) {
        let options = draft.options.to_options();
        let renamed_from = draft
            .original_name
            .as_deref()
            .filter(|&original| original != preset_name);
        if let Some(original) = renamed_from {
            self.settings.uploads.options.remove(original);
        }
        self.settings
            .uploads
            .options
            .insert(preset_name.to_owned(), options);
        self.save_settings();
    }

    pub(crate) fn remove_preset(&mut self, position: usize) {
        let Some(preset) = self.uploads_ui.remove_preset_at(position) else {
            return;
        };
        if let Err(error) = photorig_transfer::keychain::delete_password(preset.keychain_account())
        {
            self.notices.report_problem("Password not removed", &error);
        }
        if let Err(error) =
            photorig_transfer::keychain::delete_passphrase(preset.keychain_account())
        {
            self.notices
                .report_problem("Passphrase not removed", &error);
        }
        let name = preset.name;
        if self.settings.uploads.options.remove(&name).is_some() {
            self.save_settings();
        }
        if let Err(error) = self.config.save_upload_presets(self.uploads_ui.presets()) {
            self.notices
                .report_problem("Upload presets not saved", &error);
        }
    }

    pub(crate) fn test_preset_connection(&mut self) {
        let Some(draft) = self.preset_draft() else {
            return;
        };
        let preset = preset_from_draft(draft);
        let name = preset.name.clone();
        let host_is_new = self.uploads_ui.names_another_host(&preset);
        let destination = destination_to_test(
            &preset,
            host_is_new,
            &draft.password.text,
            &draft.passphrase.text,
        );
        let destination = match destination {
            Ok(destination) => destination,
            Err(error) => {
                self.show_connection_test(ConnectionTest::Failed(failure_problem(&error)));
                return;
            }
        };
        self.show_connection_test(ConnectionTest::Running);
        let sink = self.uploads.sink();
        let known_hosts = self.config.known_hosts.clone();
        let spawned = std::thread::Builder::new()
            .name("connection-test".into())
            .spawn(move || {
                let outcome =
                    run_connection_test(&destination, CONNECT_TIMEOUT, known_hosts.as_deref());
                sink.deliver(WorkNotice::ConnectionTested {
                    preset: name,
                    outcome,
                });
            });
        if let Err(failure) = spawned {
            self.show_connection_test(ConnectionTest::Failed(Problem::new(
                "Cannot start the test",
                failure.to_string(),
            )));
        }
    }

    fn show_connection_test(&mut self, test: ConnectionTest) {
        if let Some(draft) = self.preset_draft_mut() {
            draft.test = test;
        }
    }

    fn record_connection_test(&mut self, preset: String, outcome: TestOutcome) {
        let Some(window) = self.overlay.settings_window_mut() else {
            self.uploads_ui
                .note_the_test_of_a_closed_review(&preset, &outcome);
            return;
        };
        let upload_settings = &mut window.upload;
        if !upload_settings.editing || upload_settings.draft.name.text.trim() != preset {
            return;
        }
        upload_settings.draft.test = match outcome {
            TestOutcome::Connected { host_key } => ConnectionTest::Connected(host_key),
            TestOutcome::Untrusted(prompt) => ConnectionTest::Untrusted(prompt),
            TestOutcome::Failed(problem) => ConnectionTest::Failed(problem),
        };
    }

    pub(crate) fn cancel_upload_job(&mut self, job: JobId) {
        match self.uploads.cancel_preparing(job) {
            None => return self.uploads.cancel(job),
            Some(CanceledPreparation::OfARetryWhileWaiting) => {}
            Some(CanceledPreparation::BeforePlanning { photo }) => {
                self.uploads.marks.clear_sending_mark(&photo)
            }
            Some(CanceledPreparation::OfFile) => {
                self.log_the_cancellation_of(job);
                self.uploads.clear_sending_mark_of(job);
            }
        }
        self.uploads.find_the_waiting_photos();
        self.drop_quit_confirmation_once_work_ends();
        self.uploads.clear_failed_uploads_if_the_queue_is_empty();
    }

    fn log_the_cancellation_of(&mut self, job: JobId) {
        let Some(view) = self.uploads.view_of(job) else {
            return;
        };
        let (destination, name) = (view.destination_name.clone(), view.file_name.clone());
        let folder = self.uploads.log_folder_of(job).map(Path::to_owned);
        self.write_upload_log_line(folder.as_deref(), &destination, &name, "canceled");
    }

    pub(crate) fn retry_upload_job(&mut self, job: JobId) {
        self.retry_upload_jobs(&[job]);
    }

    pub(crate) fn retry_failed_uploads(&mut self) {
        let failed: Vec<JobId> = self.uploads.failed_jobs().collect();
        self.retry_upload_jobs(&failed);
    }

    fn retry_upload_jobs(&mut self, jobs: &[JobId]) {
        let check = self.metadata.retry_unsaved_then_check();
        let mut not_started = Vec::new();
        for &job in jobs {
            let presets = &self.uploads_ui.presets().presets;
            match self.uploads.retry(job, check.clone(), presets) {
                Ok(()) => self.uploads.mark_sending_again(job),
                Err(reason) => not_started.push(upload_not_started(&self.uploads, job, reason)),
            }
        }
        if !not_started.is_empty() {
            self.notices
                .show_failure(upload_failures_problem(&not_started));
        }
    }
}

impl Uploads {
    fn clear_failed_uploads_if_the_queue_is_empty(&mut self) {
        if self.unfinished_count() > 0 || self.preparations.is_preparing() {
            return;
        }
        self.clear_failed_uploads();
    }

    fn clear_sending_mark_of(&mut self, job: JobId) {
        if let Some(photo) = self.photo_of(job).filter(|_| !self.has_lost_its_file(job)) {
            self.marks.clear_sending_mark(&photo);
        }
    }
}

fn upload_not_started(uploads: &Uploads, job: JobId, reason: String) -> FailedUpload {
    let file_name = uploads.view_of(job).map(|view| view.file_name.clone());
    FailedUpload {
        file_name: file_name.unwrap_or_default(),
        reason,
    }
}

fn upload_failures_problem(failures: &[FailedUpload]) -> Problem {
    debug_assert!(
        !failures.is_empty(),
        "a failure notice has at least one failure"
    );
    match failures {
        [only] => upload_failure(&only.file_name, &only.reason),
        many => Problem::new(
            format!("{} uploads failed", many.len()),
            (many.iter())
                .map(|failure| format!("{}: {}", failure.file_name, failure.reason))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    }
}

fn queued_upload_of(
    photo: &Path,
    target: &UploadTarget,
    copy_folder: Option<PathBuf>,
    planned: PlannedFile,
) -> QueuedUpload {
    QueuedUpload {
        photo: photo.to_owned(),
        job: UploadJob {
            local_path: planned.source.clone(),
            destination: target.destination.clone(),
            remote_file_name: Some(planned.remote_file_name.clone()),
            if_exists: target.if_exists,
        },
        planned,
        destination_name: target.destination_name.clone(),
        preset_id: target.preset_id.clone(),
        temporary_file: None,
        log_folder: target.log_folder.clone(),
        copy_folder,
    }
}

// An empty field leaves what the keychain holds.
fn store_draft_secret(
    preset: &DestinationPreset,
    draft: &super::PresetDraft,
    notices: &mut Notices,
) {
    let (stored, failure) = match preset.auth {
        AuthMethod::Password if !draft.password.text.is_empty() => (
            store_password_for_the_presets_host(preset, &draft.password.text),
            "Password not saved",
        ),
        AuthMethod::KeyFile { .. } if !draft.passphrase.text.is_empty() => (
            photorig_transfer::keychain::store_passphrase(&preset.id, &draft.passphrase.text),
            "Passphrase not saved",
        ),
        _ => return,
    };
    if let Err(error) = stored {
        notices.report_problem(failure, &error);
    }
}

fn store_password_for_the_presets_host(
    preset: &DestinationPreset,
    password: &str,
) -> photorig_transfer::Result<()> {
    let host = preset.resolve()?.host;
    photorig_transfer::keychain::store_password_for_host(&preset.id, &host, password)
}

// The user kept the password field empty and named another host: the saved one goes there.
fn move_saved_password_to_the_new_host(preset: &DestinationPreset, notices: &mut Notices) {
    let moved = photorig_transfer::keychain::password(&preset.id)
        .and_then(|password| store_password_for_the_presets_host(preset, &password));
    match moved {
        Ok(()) | Err(TransferError::KeychainPasswordMissing { .. }) => {}
        Err(error) => notices.report_problem("Password not saved", &error),
    }
}

fn preset_from_draft(draft: &super::PresetDraft) -> DestinationPreset {
    let auth = match draft.sign_in() {
        super::SignInChoice::Password => AuthMethod::Password,
        super::SignInChoice::KeyFile => AuthMethod::KeyFile {
            path: draft.key_file.text.trim().to_owned(),
        },
        super::SignInChoice::SshAgent => AuthMethod::SshAgent,
    };
    let host = draft.host.text.trim().to_owned();
    let pinned_certificate = draft
        .pinned_certificate
        .clone()
        .filter(|_| draft.protocol == Protocol::Ftps && draft.pinned_host == host);
    DestinationPreset {
        id: draft.id.clone(),
        name: draft.name.text.trim().to_owned(),
        protocol: draft.protocol,
        host,
        port: draft
            .port
            .as_i64()
            .and_then(|port| u16::try_from(port).ok()),
        user: draft.user.text.trim().to_owned(),
        remote_directory: draft.remote_directory.text.trim().to_owned(),
        passive_mode: draft.passive_mode,
        auth,
        auto_send_tagged: draft.auto_send_tagged,
        include_xmp_sidecar: draft.include_xmp_sidecar,
        default_destination: draft.default_destination,
        pinned_certificate,
    }
}

fn destination_to_test(
    preset: &DestinationPreset,
    host_is_new: bool,
    typed_password: &str,
    typed_passphrase: &str,
) -> photorig_transfer::Result<ResolvedDestination> {
    preset.validate()?;
    let destination = preset.resolve()?;
    let credential = match &destination.credential {
        Credential::Keychain { .. } if !typed_password.is_empty() => {
            Credential::Password(typed_password.into())
        }
        Credential::Keychain { account } if host_is_new => {
            Credential::Password(photorig_transfer::keychain::password(account)?.into())
        }
        Credential::KeyFile { path, .. } if !typed_passphrase.is_empty() => Credential::KeyFile {
            path: path.clone(),
            passphrase: KeyPassphrase::Typed(typed_passphrase.into()),
        },
        saved => saved.clone(),
    };
    Ok(ResolvedDestination {
        credential,
        ..destination
    })
}

fn source_for_pair(record: &ImageRecord, pair_file: PairFile) -> PathBuf {
    match (record.companion_with_own_metadata(), pair_file) {
        (Some(jpeg), PairFile::Jpeg) => jpeg.to_owned(),
        _ => record.path.clone(),
    }
}

fn port_after_switching_protocol(port: Option<i64>, from: Protocol, to: Protocol) -> Option<u16> {
    let kept = port.and_then(|port| u16::try_from(port).ok());
    match kept {
        Some(port) if port != from.default_port() => Some(port),
        _ => Some(to.default_port()),
    }
}

fn export_stopped_message(count: usize, noun: &str) -> String {
    match count {
        0 => "Export cancelled".to_owned(),
        _ => format!("Export stopped after {}", counted(count, noun)),
    }
}

fn exported_message(count: usize, noun: &str) -> String {
    format!("Exported {}", counted(count, noun))
}

fn template_of(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

struct PhotoSend<'a> {
    photo: usize,
    sequence: u32,
    options: &'a Arc<SendOptions>,
    target: &'a UploadTarget,
    include_sidecar: bool,
    codes: &'a Arc<photorig_meta::CodeReplacementSet>,
    check: &'a SaveCheck,
}
