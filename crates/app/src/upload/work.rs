use std::io::Write;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use photorig_core::{ImageRecord, MetadataFields, Orientation};
use photorig_meta::{CodeReplacementSet, Crop, expand_variables, read_photo_metadata};
use photorig_preview::{RawFile, RgbaImage, decode_jpeg, orient};
use photorig_transfer::{IfExists, JobId, ResolvedDestination, UploadEvent};
use rune::Waker;

use crate::durable_copy;
use crate::facts::is_jpeg;
use crate::metadata::expansion_context;
use crate::send::{
    PlannedFile, SendOptions, SendRequest, copy_folder_for, discard_prepared_file,
    embed_in_upright_jpeg, plan_files, prepare_file, read_source_facts, save_copy,
};
use crate::state::BatchJobHandle;
use crate::upload::connection_test::TestOutcome;

const RESIZED_JPEG_QUALITY: u8 = 90;

#[derive(Clone, Default)]
pub(crate) struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Clone)]
pub(crate) struct NoticeSink {
    notices: Arc<Mutex<Vec<WorkNotice>>>,
    waker: Option<Waker>,
}

impl NoticeSink {
    pub(crate) fn new(notices: Arc<Mutex<Vec<WorkNotice>>>, waker: Option<Waker>) -> Self {
        Self { notices, waker }
    }

    pub(crate) fn deliver(&self, notice: WorkNotice) {
        if let Ok(mut pending) = self.notices.lock() {
            pending.push(notice);
        }
        if let Some(wake) = &self.waker {
            wake();
        }
    }
}

pub(crate) enum WorkNotice {
    Queue(UploadEvent),
    Planned(Box<PlannedPhoto>),
    Prepared(Box<PreparedUpload>),
    PrepareFailed {
        photo: PathBuf,
        file_name: String,
        reason: String,
        target: UploadTarget,
        job: JobId,
    },
    ConnectionTested {
        preset: String,
        outcome: TestOutcome,
    },
    CopyFailed {
        file_name: String,
        reason: String,
    },
    Exported {
        file_count: usize,
    },
    ExportCancelled {
        file_count: usize,
    },
    ExportFailed {
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct UploadTarget {
    pub(crate) destination: ResolvedDestination,
    pub(crate) destination_name: String,
    pub(crate) if_exists: IfExists,
    pub(crate) log_folder: Option<PathBuf>,
}

pub(crate) struct PreparedUpload {
    pub(crate) photo: PathBuf,
    pub(crate) target: UploadTarget,
    pub(crate) planned: PlannedFile,
    pub(crate) local_path: PathBuf,
    pub(crate) is_temporary: bool,
    pub(crate) copy_folder: Option<PathBuf>,
    pub(crate) job: JobId,
}

impl PreparedUpload {
    pub(crate) fn discard_temporary_file(&self) {
        if self.is_temporary {
            std::fs::remove_file(&self.local_path).ok();
        }
    }
}

pub(crate) struct PrepareUpload {
    pub(crate) photo: PathBuf,
    pub(crate) planned: PlannedFile,
    pub(crate) copy_folder: Option<PathBuf>,
    pub(crate) target: UploadTarget,
    pub(crate) job: JobId,
}

pub(crate) struct PhotoToPlan {
    pub(crate) record: ImageRecord,
    pub(crate) fields_in_memory: Option<MetadataFields>,
    pub(crate) orientation: Orientation,
    pub(crate) crop: Option<Crop>,
    pub(crate) options: Arc<SendOptions>,
    pub(crate) sequence: u32,
    pub(crate) include_sidecar: bool,
    pub(crate) codes: Arc<CodeReplacementSet>,
    pub(crate) target: UploadTarget,
}

pub(crate) struct PlannedPhoto {
    pub(crate) placeholder: JobId,
    pub(crate) photo: PathBuf,
    pub(crate) files: Vec<PlannedFile>,
    pub(crate) target: UploadTarget,
    pub(crate) copy_folder: Option<PathBuf>,
}

pub(crate) struct PlanPhoto {
    pub(crate) photo: PhotoToPlan,
    pub(crate) placeholder: JobId,
    pub(crate) cancel: CancelFlag,
}

pub(crate) struct PrepareFile {
    pub(crate) request: PrepareUpload,
    pub(crate) cancel: CancelFlag,
}

pub(crate) enum PrepareWork {
    PlanPhoto(Box<PlanPhoto>),
    PrepareFile(Box<PrepareFile>),
}

impl PrepareWork {
    pub(crate) fn cancel(&self) -> &CancelFlag {
        match self {
            Self::PlanPhoto(plan) => &plan.cancel,
            Self::PrepareFile(file) => &file.cancel,
        }
    }
}

pub(crate) struct ExportEntry {
    pub(crate) source: PathBuf,
    pub(crate) record: ImageRecord,
    pub(crate) orientation: Orientation,
    pub(crate) rename: Option<String>,
    pub(crate) resize: Option<u32>,
}

pub(crate) struct ExportRequest {
    pub(crate) folder: PathBuf,
    pub(crate) entries: Vec<ExportEntry>,
}

pub(crate) fn relay_queue_events(events: Receiver<UploadEvent>, sink: NoticeSink) {
    for event in events {
        sink.deliver(WorkNotice::Queue(event));
    }
}

pub(crate) fn start_prepare_worker(
    sink: NoticeSink,
) -> Option<(Sender<PrepareWork>, JoinHandle<()>)> {
    let (requests, received) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("upload-prepare".into())
        .spawn(move || prepare_each(received, sink))
        .ok()?;
    Some((requests, worker))
}

fn prepare_each(works: Receiver<PrepareWork>, sink: NoticeSink) {
    for work in works {
        if let Some(notice) = run_prepare_work(work) {
            sink.deliver(notice);
        }
    }
}

pub(crate) fn run_prepare_work(work: PrepareWork) -> Option<WorkNotice> {
    if work.cancel().is_cancelled() {
        return None;
    }
    match work {
        PrepareWork::PlanPhoto(plan) => Some(plan_photo(*plan)),
        PrepareWork::PrepareFile(file) => prepare_one_file(*file),
    }
}

fn plan_photo(plan: PlanPhoto) -> WorkNotice {
    let PlanPhoto {
        photo, placeholder, ..
    } = plan;
    let fields_on_disk;
    let fields = match &photo.fields_in_memory {
        Some(fields) => fields,
        None => {
            fields_on_disk = fields_of(&photo.record.path);
            &fields_on_disk
        }
    };
    let request = SendRequest {
        record: &photo.record,
        fields,
        orientation: photo.orientation,
        crop: photo.crop,
        options: &photo.options,
        sequence: photo.sequence,
        include_sidecar: photo.include_sidecar,
        codes: &photo.codes,
    };
    let files = plan_files(&request);
    let copy_folder = copy_folder_for(&photo.options, &photo.record.path);
    WorkNotice::Planned(Box::new(PlannedPhoto {
        placeholder,
        photo: photo.record.path,
        files,
        target: photo.target,
        copy_folder,
    }))
}

fn prepare_one_file(file: PrepareFile) -> Option<WorkNotice> {
    let PrepareFile { request, cancel } = file;
    match prepare_file(&request.planned) {
        Ok(prepared) if cancel.is_cancelled() => {
            discard_prepared_file(&prepared);
            None
        }
        Ok(prepared) => Some(WorkNotice::Prepared(Box::new(PreparedUpload {
            photo: request.photo,
            target: request.target,
            planned: request.planned,
            local_path: prepared.local_path,
            is_temporary: prepared.is_temporary,
            copy_folder: request.copy_folder,
            job: request.job,
        }))),
        Err(failure) => Some(WorkNotice::PrepareFailed {
            photo: request.photo,
            file_name: request.planned.remote_file_name,
            reason: failure.to_string(),
            target: request.target,
            job: request.job,
        }),
    }
}

enum ExportOutcome {
    Completed { file_count: usize },
    Cancelled { file_count: usize },
}

pub(crate) fn run_export(request: ExportRequest, sink: NoticeSink, job: BatchJobHandle) {
    let outcome = export_each_entry(&request, |position, entry| {
        announce_entry_unless_cancelled(&job, position, entry)
    });
    match outcome {
        Ok(ExportOutcome::Completed { file_count }) => {
            sink.deliver(WorkNotice::Exported { file_count })
        }
        Ok(ExportOutcome::Cancelled { file_count }) => {
            sink.deliver(WorkNotice::ExportCancelled { file_count })
        }
        Err(reason) => sink.deliver(WorkNotice::ExportFailed { reason }),
    }
    job.finish();
}

fn announce_entry_unless_cancelled(
    job: &BatchJobHandle,
    position: usize,
    entry: &ExportEntry,
) -> ControlFlow<()> {
    if job.is_cancelled() {
        return ControlFlow::Break(());
    }
    job.advance(position, Some(file_name_of(&entry.source)));
    ControlFlow::Continue(())
}

fn export_each_entry(
    request: &ExportRequest,
    mut before_each_entry: impl FnMut(usize, &ExportEntry) -> ControlFlow<()>,
) -> Result<ExportOutcome, String> {
    for (position, entry) in request.entries.iter().enumerate() {
        if before_each_entry(position, entry).is_break() {
            return Ok(ExportOutcome::Cancelled {
                file_count: position,
            });
        }
        if position == 0 {
            std::fs::create_dir_all(&request.folder).map_err(export_failure(&request.folder))?;
        }
        export_entry(entry, &request.folder)?;
    }
    Ok(ExportOutcome::Completed {
        file_count: request.entries.len(),
    })
}

fn export_entry(entry: &ExportEntry, folder: &Path) -> Result<(), String> {
    let wanted_name = exported_name(entry);
    match entry.resize {
        Some(long_edge) => {
            let jpeg = resized_jpeg_with_metadata(&entry.source, entry.orientation, long_edge)?;
            durable_copy::write_to_free_name(folder, &wanted_name, |file| file.write_all(&jpeg))
                .map(drop)
                .map_err(|failure| failure.to_string())
        }
        None => {
            std::fs::File::open(&entry.source)
                .map_err(|failure| read_failure(&entry.source, failure.to_string()))?;
            durable_copy::copy_to_free_name(&entry.source, folder, &wanted_name)
                .map(drop)
                .map_err(|failure| failure.to_string())
        }
    }
}

fn exported_name(entry: &ExportEntry) -> String {
    let template = entry
        .rename
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    let base = match template {
        Some(template) => {
            let fields = fields_of(&entry.source);
            let expanded =
                expand_variables(template, &expansion_context(&entry.record, &fields)).text;
            usable_file_name(&with_only_file_name_characters(&expanded))
                .unwrap_or_else(|| file_name_of(&entry.source))
        }
        None => file_name_of(&entry.source),
    };
    match entry.resize {
        Some(_) => as_jpeg_name(&base),
        None => with_extension(&base, &source_extension(&entry.source)),
    }
}

const CHARACTERS_NO_FILE_NAME_MAY_HOLD: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

fn with_only_file_name_characters(name: &str) -> String {
    name.chars()
        .map(|character| match is_forbidden_in_file_names(character) {
            true => '_',
            false => character,
        })
        .collect()
}

fn is_forbidden_in_file_names(character: char) -> bool {
    character.is_control() || CHARACTERS_NO_FILE_NAME_MAY_HOLD.contains(&character)
}

fn usable_file_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    let refers_to_a_folder = matches!(trimmed, "" | "." | "..");
    (!refers_to_a_folder).then(|| trimmed.to_owned())
}

pub(crate) fn source_extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn fields_of(source: &Path) -> MetadataFields {
    read_photo_metadata(source)
        .map(|metadata| metadata.fields)
        .unwrap_or_default()
}

pub(crate) fn with_extension(name: &str, extension: &str) -> String {
    if extension.is_empty() || Path::new(name).extension().is_some() {
        return name.to_owned();
    }
    format!("{name}.{extension}")
}

fn as_jpeg_name(name: &str) -> String {
    Path::new(name)
        .with_extension("jpg")
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn file_name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn resized_jpeg_with_metadata(
    source: &Path,
    orientation: Orientation,
    long_edge: u32,
) -> Result<Vec<u8>, String> {
    let pixels = upright_pixels(source, orientation, long_edge)?;
    let encoded =
        photorig_preview::encode_jpeg(&pixels, RESIZED_JPEG_QUALITY).map_err(|failure| {
            format!(
                "cannot encode {}: {failure}",
                photorig_core::path::display_path(source)
            )
        })?;
    let metadata = read_photo_metadata(source).unwrap_or_default();
    let source_facts = read_source_facts(source).map_err(|failure| failure.to_string())?;
    embed_in_upright_jpeg(&encoded, &metadata, &source_facts)
        .map_err(|failure| format!("cannot embed metadata: {failure}"))
}

fn upright_pixels(
    source: &Path,
    orientation: Orientation,
    long_edge: u32,
) -> Result<RgbaImage, String> {
    let stored = stored_pixels(source, long_edge)?;
    Ok(orient(stored, orientation))
}

fn stored_pixels(source: &Path, long_edge: u32) -> Result<RgbaImage, String> {
    if is_jpeg(source) {
        let bytes =
            std::fs::read(source).map_err(|failure| read_failure(source, failure.to_string()))?;
        return decode_jpeg(&bytes, Some(long_edge))
            .map_err(|failure| read_failure(source, failure.to_string()));
    }
    let mut file =
        RawFile::open(source).map_err(|failure| read_failure(source, failure.to_string()))?;
    let preferred = *file
        .info
        .preview_for(long_edge)
        .ok_or_else(|| read_failure(source, "it has no preview".to_owned()))?;
    let mut candidates = vec![preferred];
    candidates.extend(
        file.info
            .previews
            .iter()
            .rev()
            .filter(|fallback| **fallback != preferred)
            .copied(),
    );
    let mut last_failure = String::new();
    for preview in candidates {
        let decoded = file
            .read(&preview)
            .and_then(|bytes| preview.decode(&bytes, Some(long_edge)));
        match decoded {
            Ok(stored) => return Ok(stored),
            Err(failure) => last_failure = failure.to_string(),
        }
    }
    Err(read_failure(source, last_failure))
}

fn read_failure(path: &Path, message: String) -> String {
    format!(
        "cannot read {}: {message}",
        photorig_core::path::display_path(path)
    )
}

fn export_failure(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |failure| {
        format!(
            "cannot write {}: {failure}",
            photorig_core::path::display_path(path)
        )
    }
}

pub(crate) struct PendingCopy {
    pub(crate) source: PathBuf,
    pub(crate) folder: PathBuf,
    pub(crate) file_name: String,
    pub(crate) delete_source: bool,
}

pub(crate) fn save_copy_in_background(copy: PendingCopy, sink: NoticeSink) {
    let spawned = std::thread::Builder::new()
        .name("save-copy".into())
        .spawn(move || {
            let saved = save_copy(&copy.source, &copy.folder, &copy.file_name);
            if copy.delete_source {
                std::fs::remove_file(&copy.source).ok();
            }
            if let Err(failure) = saved {
                sink.deliver(WorkNotice::CopyFailed {
                    file_name: copy.file_name,
                    reason: failure.to_string(),
                });
            }
        });
    if let Err(failure) = spawned {
        eprintln!("save copy: {failure}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn export_everything(request: &ExportRequest) -> usize {
        let outcome = export_each_entry(request, |_, _| ControlFlow::Continue(())).unwrap();
        match outcome {
            ExportOutcome::Completed { file_count } => file_count,
            ExportOutcome::Cancelled { .. } => panic!("nothing cancels this export"),
        }
    }

    fn a_target() -> UploadTarget {
        UploadTarget {
            destination: ResolvedDestination {
                protocol: photorig_transfer::Protocol::Ftp,
                host: "127.0.0.1".into(),
                port: 1,
                username: "photographer".into(),
                remote_directory: String::new(),
                passive_mode: true,
                credential: photorig_transfer::Credential::Password("secret".into()),
                pinned_certificate: None,
            },
            destination_name: "agency".into(),
            if_exists: IfExists::default(),
            log_folder: None,
        }
    }

    fn headline_fields(headline: &str) -> MetadataFields {
        MetadataFields {
            headline: Some(headline.to_owned()),
            ..MetadataFields::default()
        }
    }

    fn plan_work_renamed_by_headline(
        source: &Path,
        fields_in_memory: Option<MetadataFields>,
        cancel: &CancelFlag,
    ) -> PrepareWork {
        let mut record = crate::state::tests::record_named("a");
        record.path = source.to_owned();
        let options = SendOptions {
            rename_template: "{headline}".into(),
            ..SendOptions::default()
        };
        PrepareWork::PlanPhoto(Box::new(PlanPhoto {
            photo: PhotoToPlan {
                record,
                fields_in_memory,
                orientation: Orientation::Normal,
                crop: None,
                options: Arc::new(options),
                sequence: 1,
                include_sidecar: false,
                codes: Arc::new(CodeReplacementSet::empty(None)),
                target: a_target(),
            },
            placeholder: JobId(1),
            cancel: cancel.clone(),
        }))
    }

    fn planned_names_of(notice: Option<WorkNotice>) -> Vec<String> {
        let Some(WorkNotice::Planned(planned)) = notice else {
            panic!("a planned photo");
        };
        (planned.files.into_iter())
            .map(|file| file.remote_file_name)
            .collect()
    }

    fn jpeg_with_a_stored_headline(folder: &Path) -> PathBuf {
        let source = jpeg_source(folder, "a.jpg");
        let stored = photorig_meta::PhotoMetadata {
            fields: headline_fields("OnDisk"),
            ..Default::default()
        };
        photorig_meta::write_photo_metadata(&source, &stored).unwrap();
        source
    }

    #[test]
    fn planning_names_a_photo_from_the_fields_in_memory_when_it_has_edits() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_with_a_stored_headline(folder.path());
        let work = plan_work_renamed_by_headline(
            &source,
            Some(headline_fields("Edited")),
            &CancelFlag::default(),
        );

        assert_eq!(planned_names_of(run_prepare_work(work)), ["Edited.jpg"]);
    }

    #[test]
    fn planning_reads_the_stored_fields_of_a_photo_nobody_opened() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_with_a_stored_headline(folder.path());
        let work = plan_work_renamed_by_headline(&source, None, &CancelFlag::default());

        assert_eq!(planned_names_of(run_prepare_work(work)), ["OnDisk.jpg"]);
    }

    #[test]
    fn work_that_was_canceled_before_it_started_does_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_with_a_stored_headline(folder.path());
        let cancel = CancelFlag::default();
        cancel.cancel();
        let work = plan_work_renamed_by_headline(&source, None, &cancel);

        assert!(run_prepare_work(work).is_none());
    }

    #[test]
    fn a_rename_without_an_extension_gains_the_sources_extension() {
        assert_eq!(with_extension("a-final", "NEF"), "a-final.NEF");
        assert_eq!(with_extension("a.NEF", "jpg"), "a.NEF");
    }

    #[test]
    fn a_resized_export_always_ends_in_jpg() {
        assert_eq!(as_jpeg_name("a.NEF"), "a.jpg");
        assert_eq!(as_jpeg_name("a-final"), "a-final.jpg");
    }

    #[test]
    fn exports_a_copy_and_a_resized_jpeg_with_embedded_metadata() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.jpg");
        std::fs::write(
            &source,
            crate::facts::tests::jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
        )
        .unwrap();

        let request = ExportRequest {
            folder: folder.path().join("out").to_owned(),
            entries: vec![
                ExportEntry {
                    source: source.clone(),
                    record: crate::state::tests::record_named("a"),
                    orientation: Orientation::Normal,
                    rename: Some("{filenamebase}-copy".into()),
                    resize: None,
                },
                ExportEntry {
                    source: source.clone(),
                    record: crate::state::tests::record_named("a"),
                    orientation: Orientation::Normal,
                    rename: None,
                    resize: Some(24),
                },
            ],
        };

        let exported = export_everything(&request);

        assert_eq!(exported, 2);
        assert_eq!(
            std::fs::read(request.folder.join("a-copy.jpg")).unwrap(),
            std::fs::read(&source).unwrap()
        );
        let resized = std::fs::read(request.folder.join("a.jpg")).unwrap();
        let decoded = decode_jpeg(&resized, None).unwrap();
        assert_eq!(decoded.width.max(decoded.height), 24);
        assert!(
            photorig_meta::read_jpeg_segments(&mut &resized[..])
                .unwrap()
                .xmp_packet()
                .is_some()
        );
    }

    #[test]
    fn a_resized_export_keeps_the_exif_and_the_profile_of_its_source() {
        use crate::send::embedded_camera_tests as camera;
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.jpg");
        std::fs::write(
            &source,
            camera::jpeg_from_a_camera_with_an_adobe_rgb_profile(),
        )
        .unwrap();
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![ExportEntry {
                resize: Some(48),
                ..copy_entry(&source)
            }],
        };

        export_everything(&request);

        let resized = std::fs::read(request.folder.join("a.jpg")).unwrap();
        let written = camera::exif_of(&resized);
        assert_eq!(written.camera.model.as_deref(), Some("NIKON Z 6"));
        assert_eq!(written.capture_time, Some(camera::capture_time()));
        assert_eq!(written.orientation, Orientation::Normal);
        assert_eq!(
            camera::profile_of(&resized),
            Some(camera::adobe_rgb_profile())
        );
    }

    fn jpeg_source(folder: &Path, name: &str) -> PathBuf {
        let source = folder.join(name);
        std::fs::write(
            &source,
            crate::facts::tests::jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
        )
        .unwrap();
        source
    }

    fn copy_entry(source: &Path) -> ExportEntry {
        ExportEntry {
            source: source.to_owned(),
            record: crate::state::tests::record_named("a"),
            orientation: Orientation::Normal,
            rename: None,
            resize: None,
        }
    }

    #[test]
    fn an_export_never_overwrites_a_file_that_is_already_there() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let out = folder.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("a.jpg"), b"someone else's file").unwrap();
        let request = ExportRequest {
            folder: out.clone(),
            entries: vec![copy_entry(&source), copy_entry(&source)],
        };

        let exported = export_everything(&request);

        assert_eq!(exported, 2);
        assert_eq!(
            std::fs::read(out.join("a.jpg")).unwrap(),
            b"someone else's file"
        );
        let original = std::fs::read(&source).unwrap();
        assert_eq!(std::fs::read(out.join("a_1.jpg")).unwrap(), original);
        assert_eq!(std::fs::read(out.join("a_2.jpg")).unwrap(), original);
    }

    fn export_until_the_first_entries_are_done(
        request: &ExportRequest,
        allowed: usize,
    ) -> ExportOutcome {
        export_each_entry(request, |position, _| match position < allowed {
            true => ControlFlow::Continue(()),
            false => ControlFlow::Break(()),
        })
        .unwrap()
    }

    #[test]
    fn a_cancelled_export_keeps_what_it_exported_and_reports_how_many() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let out = folder.path().join("out");
        let request = ExportRequest {
            folder: out.clone(),
            entries: vec![
                copy_entry(&source),
                copy_entry(&source),
                copy_entry(&source),
            ],
        };

        let outcome = export_until_the_first_entries_are_done(&request, 2);

        assert!(matches!(
            outcome,
            ExportOutcome::Cancelled { file_count: 2 }
        ));
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
    }

    #[test]
    fn an_export_cancelled_before_it_starts_creates_no_folder() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let out = folder.path().join("out");
        let request = ExportRequest {
            folder: out.clone(),
            entries: vec![copy_entry(&source)],
        };

        let outcome = export_until_the_first_entries_are_done(&request, 0);

        assert!(matches!(
            outcome,
            ExportOutcome::Cancelled { file_count: 0 }
        ));
        assert!(!out.exists());
    }

    #[test]
    fn an_export_reports_each_entry_before_it_copies_it() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![copy_entry(&source), copy_entry(&source)],
        };
        let mut reported = Vec::new();

        export_each_entry(&request, |position, _| {
            reported.push(position);
            ControlFlow::Continue(())
        })
        .unwrap();

        assert_eq!(reported, [0, 1]);
    }

    #[test]
    fn exporting_again_adds_numbered_copies_for_resized_files_too() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let resized = ExportEntry {
            resize: Some(24),
            ..copy_entry(&source)
        };
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![resized],
        };

        export_everything(&request);
        let first = std::fs::read(request.folder.join("a.jpg")).unwrap();
        export_everything(&request);

        assert_eq!(std::fs::read(request.folder.join("a.jpg")).unwrap(), first);
        assert!(request.folder.join("a_1.jpg").is_file());
    }

    fn exported_resize_of(orientation: Orientation, resize: u32) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let entry = ExportEntry {
            orientation,
            resize: Some(resize),
            ..copy_entry(&source)
        };
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![entry],
        };
        export_everything(&request);
        std::fs::read(request.folder.join("a.jpg")).unwrap()
    }

    fn orientation_written_in(jpeg: &[u8]) -> Option<Orientation> {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("exported.jpg");
        std::fs::write(&file, jpeg).unwrap();
        read_photo_metadata(&file).unwrap().orientation
    }

    #[test]
    fn a_resized_export_is_turned_the_way_the_photo_is_shown() {
        let resized = exported_resize_of(Orientation::Rotate90, 24);

        let decoded = decode_jpeg(&resized, None).unwrap();

        assert_eq!((decoded.width, decoded.height), (16, 24));
    }

    #[test]
    fn a_resized_export_does_not_ask_viewers_to_turn_it_again() {
        let resized = exported_resize_of(Orientation::Rotate90, 24);

        assert_eq!(orientation_written_in(&resized), Some(Orientation::Normal));
    }

    fn entry_renamed(source: &Path, rename: &str) -> ExportEntry {
        ExportEntry {
            rename: Some(rename.to_owned()),
            ..copy_entry(source)
        }
    }

    #[test]
    fn a_rename_with_path_separators_stays_one_file_name() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");

        let name = exported_name(&entry_renamed(&source, "{date:%Y/%m/%d}-{filenamebase}"));

        assert!(!name.contains(['/', '\\']));
        assert!(name.ends_with("-a.jpg"));
    }

    #[test]
    fn a_rename_holding_a_drive_letter_becomes_a_plain_file_name() {
        assert_eq!(
            with_only_file_name_characters("C:\\Users\\me/out*?.jpg"),
            "C__Users_me_out__.jpg"
        );
    }

    #[test]
    fn a_rename_expanding_to_a_folder_path_still_exports_into_the_export_folder() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let mut entry = entry_renamed(&source, "{folderpath}");
        entry.record.path = source.clone();
        let out = folder.path().join("out");
        let request = ExportRequest {
            folder: out.clone(),
            entries: vec![entry],
        };

        export_everything(&request);

        let exported_files = std::fs::read_dir(&out).unwrap().count();
        assert_eq!(exported_files, 1);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }

    #[test]
    fn an_empty_rename_expansion_falls_back_to_the_source_name() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");

        assert_eq!(
            exported_name(&entry_renamed(&source, "{photofolder}")),
            "a.jpg"
        );
        assert_eq!(exported_name(&entry_renamed(&source, "..")), "a.jpg");
        assert_eq!(exported_name(&entry_renamed(&source, ".")), "a.jpg");
    }
}
