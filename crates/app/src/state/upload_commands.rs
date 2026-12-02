use std::path::{Path, PathBuf};

use cull_meta::{expand_variables, sidecar_path_for};
use cull_transfer::{
    AuthMethod, Credential, DestinationPreset, Protocol, ResolvedDestination, UploadEvent,
    UploadJob,
};
use rune::{FileDialogOptions, Tx};
use rune_kit::NumberFieldState;

use super::State;
use crate::facts::is_jpeg;
use crate::metadata::expansion_context;
use crate::settings::PairFile;
use crate::state::{ConnectionTest, Overlay, UploadMark};
use crate::upload::connection_test::{TestOutcome, run_connection_test, terse_reason};
use crate::upload::work::{
    ExportEntry, ExportRequest, PrepareUpload, WorkNotice, fields_of, file_name_of, run_export,
    source_extension, with_extension,
};

const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

impl State {
    pub(crate) fn apply_upload_events(&mut self, transaction: &mut Tx) -> bool {
        let notices = self.uploads.take_notices();
        let changed = !notices.is_empty();
        for notice in notices {
            self.apply_upload_notice(notice, transaction);
        }
        changed
    }

    fn apply_upload_notice(&mut self, notice: WorkNotice, transaction: &mut Tx) {
        match notice {
            WorkNotice::Queue(event) => self.apply_queue_event(&event),
            WorkNotice::Prepared(prepared) => {
                let photo = prepared.photo;
                self.uploads.enqueue_prepared(photo, prepared);
                self.mark_upload_state(photo, UploadMark::Sending);
            }
            WorkNotice::PrepareFailed {
                photo,
                file_name,
                reason,
            } => {
                self.mark_upload_state(photo, UploadMark::Failed);
                self.show_problem(format!("{file_name}: {reason}"));
            }
            WorkNotice::ConnectionTested { preset, outcome } => {
                self.record_connection_test(preset, outcome);
            }
            WorkNotice::Exported { file_count } => {
                self.show_message(exported_message(file_count));
            }
            WorkNotice::ExportFailed { reason } => {
                self.show_problem(reason);
            }
        }
        transaction.instant();
    }

    fn apply_queue_event(&mut self, event: &UploadEvent) {
        self.uploads.apply(event);
        let (job, outcome) = match event {
            UploadEvent::Succeeded { job, .. } => (*job, Some(UploadMark::Sent)),
            UploadEvent::Failed {
                job, trust_problem, ..
            } => {
                if trust_problem.is_some() {
                    self.review_the_destination_of(*job);
                }
                (*job, Some(UploadMark::Failed))
            }
            UploadEvent::Canceled { job, .. } => (*job, None),
            _ => return,
        };
        self.uploads.forget_temporary_file(job);
        if outcome.is_none() {
            self.clear_sending_mark_of(job);
        }
        if let Some(mark) = outcome
            && let Some(photo) = self.uploads.photo_of(job)
            && let Some(record) = self.records.get(photo)
        {
            self.uploads.set_mark(record.id, mark);
        }
    }

    fn review_the_destination_of(&mut self, job: cull_transfer::JobId) {
        let destination_name = self
            .uploads
            .jobs
            .iter()
            .find(|view| view.job == job)
            .map(|view| view.destination_name.clone());
        if let Some(name) = destination_name {
            self.review_untrusted_destination(&name);
        }
    }

    fn clear_sending_mark_of(&mut self, job: cull_transfer::JobId) {
        let Some(photo) = self.uploads.photo_of(job) else {
            return;
        };
        if let Some(record) = self.records.get(photo) {
            self.uploads.clear_sending_mark(record.id);
        }
    }

    fn mark_upload_state(&mut self, photo: usize, mark: UploadMark) {
        if let Some(record) = self.records.get(photo) {
            let id = record.id;
            self.uploads.set_mark(id, mark);
        }
    }

    pub(crate) fn send_from_upload_dialog(&mut self) {
        let Some(preset_name) = self.upload_dialog.destination.clone() else {
            return;
        };
        let pair_file = self.upload_dialog.pair_file;
        let options = self.upload_dialog.options();
        let rename = options.rename();
        let resize = options.resize_long_edge;
        self.overlay = Overlay::None;
        self.settings.uploads.pair_file = pair_file;
        self.settings.uploads.last_destination = Some(preset_name.clone());
        self.settings
            .uploads
            .options
            .insert(preset_name.clone(), options);
        self.save_settings();
        let Some(preset) = self.upload_presets.find(&preset_name).cloned() else {
            return;
        };
        match preset.resolve() {
            Ok(destination) => self.send_selection(
                destination,
                &preset_name,
                pair_file,
                rename,
                resize,
                preset.include_xmp_sidecar,
            ),
            Err(error) => self.report_problem("Cannot send", &error),
        }
    }

    pub(super) fn auto_send_newly_tagged(&mut self, targets: &[usize]) {
        let auto_send: Vec<DestinationPreset> = self
            .upload_presets
            .presets
            .iter()
            .filter(|preset| preset.auto_send_tagged)
            .cloned()
            .collect();
        let newly_tagged: Vec<usize> = targets
            .iter()
            .copied()
            .filter(|&index| self.records.get(index).is_some_and(|record| record.tagged))
            .collect();
        if auto_send.is_empty() || newly_tagged.is_empty() {
            return;
        }
        let pair_file = self.settings.uploads.pair_file;
        for preset in auto_send {
            let name = preset.name.clone();
            match preset.resolve() {
                Ok(destination) => self.send_selection(
                    destination,
                    &name,
                    pair_file,
                    None,
                    None,
                    preset.include_xmp_sidecar,
                ),
                Err(error) => self.report_problem("Auto-send", &error),
            }
        }
    }

    pub(crate) fn send_selection(
        &mut self,
        destination: ResolvedDestination,
        destination_name: &str,
        pair_file: PairFile,
        rename: Option<String>,
        resize: Option<u32>,
        include_sidecar: bool,
    ) {
        for photo in self.selected_indices() {
            let Some(record) = self.records.get(photo) else {
                continue;
            };
            let source = source_for_pair(record, pair_file);
            let remote_name = self.remote_name_for(photo, &source, rename.as_deref());
            match resize.filter(|_| is_jpeg(&source)) {
                Some(long_edge) => self.prepare_resized_source(
                    photo,
                    source,
                    long_edge,
                    remote_name,
                    destination.clone(),
                    destination_name,
                ),
                None => {
                    self.enqueue_source(
                        photo,
                        &source,
                        remote_name.clone(),
                        destination.clone(),
                        destination_name,
                    );
                    if include_sidecar {
                        self.enqueue_sidecar_of(
                            photo,
                            &source,
                            remote_name.as_deref(),
                            &destination,
                            destination_name,
                        );
                    }
                }
            }
        }
    }

    fn prepare_resized_source(
        &mut self,
        photo: usize,
        source: PathBuf,
        long_edge: u32,
        remote_file_name: Option<String>,
        destination: ResolvedDestination,
        destination_name: &str,
    ) {
        let request = PrepareUpload {
            photo,
            source: source.clone(),
            long_edge,
            remote_file_name,
            destination,
            destination_name: destination_name.to_owned(),
        };
        if let Err(reason) = self.uploads.prepare_resized(request) {
            self.mark_upload_state(photo, UploadMark::Failed);
            self.show_problem(format!("{}: {reason}", file_name_of(&source)));
        }
    }

    fn enqueue_source(
        &mut self,
        photo: usize,
        source: &Path,
        remote_name: Option<String>,
        destination: ResolvedDestination,
        destination_name: &str,
    ) {
        let display_name = remote_name.clone().unwrap_or_else(|| file_name_of(source));
        let job = UploadJob {
            local_path: source.to_owned(),
            destination,
            remote_file_name: remote_name,
        };
        self.uploads
            .enqueue(photo, job, display_name, destination_name.to_owned(), None);
        self.mark_upload_state(photo, UploadMark::Sending);
    }

    fn enqueue_sidecar_of(
        &mut self,
        photo: usize,
        raw: &Path,
        raw_remote_name: Option<&str>,
        destination: &ResolvedDestination,
        destination_name: &str,
    ) {
        if is_jpeg(raw) {
            return;
        }
        let sidecar = sidecar_path_for(raw);
        if !sidecar.is_file() {
            return;
        }
        let remote_name = raw_remote_name.map(sidecar_name_for);
        self.enqueue_source(
            photo,
            &sidecar,
            remote_name,
            destination.clone(),
            destination_name,
        );
    }

    fn remote_name_for(
        &mut self,
        photo: usize,
        source: &Path,
        template: Option<&str>,
    ) -> Option<String> {
        let template = template.map(str::trim).filter(|text| !text.is_empty())?;
        let record = self.records.get(photo)?;
        let fields = self
            .metadata
            .fields(record.id)
            .cloned()
            .unwrap_or_else(|| fields_of(source));
        let expansion = expand_variables(template, &expansion_context(record, &fields));
        Some(with_extension(&expansion.text, &source_extension(source)))
    }

    pub(crate) fn choose_export_folder(&mut self, transaction: &mut Tx) {
        let options = FileDialogOptions {
            title: "Export".into(),
            ..FileDialogOptions::default()
        };
        transaction.open_folder(options, |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(folder)) => state.export_dialog.folder = Some(folder),
                Ok(None) => {}
                Err(error) => state.report_problem("Folder dialog failed", &error),
            }
        });
    }

    pub(crate) fn run_export(&mut self) {
        let Some(folder) = self.export_dialog.folder.clone() else {
            return;
        };
        let rename = template_of(&self.export_dialog.rename.text);
        let resize = self.export_dialog.resize.pixels();
        let pair_file = self.settings.uploads.pair_file;
        let entries: Vec<ExportEntry> = self
            .selected_indices()
            .into_iter()
            .filter_map(|photo| {
                let record = self.records.get(photo)?;
                Some(ExportEntry {
                    source: source_for_pair(record, pair_file),
                    record: record.clone(),
                    rename: rename.clone(),
                    resize,
                })
            })
            .collect();
        self.overlay = Overlay::None;
        if entries.is_empty() {
            return;
        }
        let request = ExportRequest { folder, entries };
        let sink = self.uploads.sink();
        match std::thread::Builder::new()
            .name("export".into())
            .spawn(move || run_export(request, sink))
        {
            Ok(_) => {}
            Err(failure) => self.show_problem(format!("cannot start the export: {failure}")),
        }
    }

    pub(crate) fn start_new_preset(&mut self) {
        self.settings_window.upload.draft = super::PresetDraft::blank();
        self.settings_window.upload.editing = true;
    }

    pub(crate) fn start_editing_preset(&mut self, position: usize) {
        let Some(preset) = self.upload_presets.presets.get(position) else {
            return;
        };
        self.settings_window.upload.draft = super::PresetDraft::editing(preset);
        self.settings_window.upload.editing = true;
    }

    pub(crate) fn cancel_preset_draft(&mut self) {
        self.settings_window.upload.editing = false;
    }

    pub(crate) fn set_preset_protocol(&mut self, protocol: Protocol) {
        let draft = &mut self.settings_window.upload.draft;
        let port = port_after_switching_protocol(draft.port.as_i64(), draft.protocol, protocol);
        draft.port = NumberFieldState::new(port.map(f64::from));
        draft.protocol = protocol;
    }

    pub(crate) fn toggle_preset_passive_mode(&mut self) {
        let draft = &mut self.settings_window.upload.draft;
        draft.passive_mode = !draft.passive_mode;
    }

    pub(crate) fn toggle_preset_auto_send(&mut self) {
        let draft = &mut self.settings_window.upload.draft;
        draft.auto_send_tagged = !draft.auto_send_tagged;
    }

    pub(crate) fn toggle_preset_sidecar(&mut self) {
        let draft = &mut self.settings_window.upload.draft;
        draft.include_xmp_sidecar = !draft.include_xmp_sidecar;
    }

    pub(crate) fn save_preset_draft(&mut self) {
        let preset = self.preset_from_draft();
        if let Err(error) = preset.validate() {
            self.show_problem(format!("Preset not saved: {error}"));
            return;
        }
        self.store_draft_password(&preset.id);
        if preset.default_destination {
            self.clear_default_destination_flags();
        }
        self.upload_presets.upsert(preset);
        if let Err(error) = self.config.save_upload_presets(&self.upload_presets) {
            self.report_problem("Upload presets not saved", &error);
        }
        self.settings_window.upload.editing = false;
    }

    fn clear_default_destination_flags(&mut self) {
        for preset in &mut self.upload_presets.presets {
            preset.default_destination = false;
        }
    }

    pub(crate) fn remove_preset(&mut self, position: usize) {
        let Some(preset) = self.upload_presets.presets.get(position) else {
            return;
        };
        let name = preset.name.clone();
        if let Err(error) = cull_transfer::keychain::delete_password(preset.keychain_account()) {
            self.report_problem("Password not removed", &error);
        }
        self.upload_presets.remove(&name);
        if let Err(error) = self.config.save_upload_presets(&self.upload_presets) {
            self.report_problem("Upload presets not saved", &error);
        }
    }

    pub(crate) fn test_preset_connection(&mut self) {
        let preset = self.preset_from_draft();
        let name = preset.name.clone();
        let destination = match self.destination_to_test(&preset) {
            Ok(destination) => destination,
            Err(error) => {
                self.settings_window.upload.draft.test =
                    ConnectionTest::Failed(terse_reason(&error));
                return;
            }
        };
        self.settings_window.upload.draft.test = ConnectionTest::Running;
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
            self.settings_window.upload.draft.test =
                ConnectionTest::Failed(format!("cannot start the test: {failure}"));
        }
    }

    fn destination_to_test(
        &self,
        preset: &DestinationPreset,
    ) -> cull_transfer::Result<ResolvedDestination> {
        preset.validate()?;
        let destination = preset.resolve()?;
        let typed = &self.settings_window.upload.draft.password.text;
        let credential = match (&destination.credential, typed.is_empty()) {
            (Credential::Keychain { .. }, false) => Credential::Password(typed.clone()),
            (existing, _) => existing.clone(),
        };
        Ok(ResolvedDestination {
            credential,
            ..destination
        })
    }

    fn record_connection_test(&mut self, preset: String, outcome: TestOutcome) {
        let upload_settings = &mut self.settings_window.upload;
        if !upload_settings.editing || upload_settings.draft.name.text.trim() != preset {
            return;
        }
        upload_settings.draft.test = match outcome {
            TestOutcome::Connected { host_key } => ConnectionTest::Connected(host_key),
            TestOutcome::Untrusted(prompt) => ConnectionTest::Untrusted(prompt),
            TestOutcome::Failed(reason) => ConnectionTest::Failed(reason),
        };
    }

    fn preset_from_draft(&self) -> DestinationPreset {
        let draft = &self.settings_window.upload.draft;
        let key_file = draft.key_file.text.trim().to_owned();
        let auth = match (draft.protocol, key_file.is_empty()) {
            (Protocol::Sftp, false) => AuthMethod::KeyFile { path: key_file },
            _ => AuthMethod::Password,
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

    fn store_draft_password(&mut self, preset_id: &str) {
        let typed = self.settings_window.upload.draft.password.text.clone();
        if typed.is_empty() {
            return;
        }
        if let Err(error) = cull_transfer::keychain::store_password(preset_id, &typed) {
            self.report_problem("Password not saved", &error);
        }
    }

    pub(crate) fn cancel_upload_job(&mut self, job: cull_transfer::JobId) {
        self.uploads.cancel(job);
    }

    pub(crate) fn retry_upload_job(&mut self, job: cull_transfer::JobId) {
        self.uploads.retry(job);
        if let Some(photo) = self.uploads.photo_of(job) {
            self.mark_upload_state(photo, UploadMark::Sending);
        }
    }
}

fn source_for_pair(record: &cull_core::ImageRecord, pair_file: PairFile) -> PathBuf {
    match (&record.companion, pair_file) {
        (Some(companion), PairFile::Jpeg) => companion.clone(),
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

fn exported_message(count: usize) -> String {
    match count {
        1 => "Exported 1 photo".to_owned(),
        _ => format!("Exported {count} photos"),
    }
}

fn sidecar_name_for(raw_remote_name: &str) -> String {
    Path::new(raw_remote_name)
        .with_extension("xmp")
        .to_string_lossy()
        .into_owned()
}

fn template_of(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}
