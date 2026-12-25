use std::io::Write;
use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use photorig_core::{ImageRecord, MetadataFields, Orientation, is_video_path};
use photorig_meta::{
    CodeReplacementSet, Crop, CropStatement, PhotoMetadata, expand_hot_codes_then_variables,
    read_photo_metadata,
};
use photorig_transfer::{IfExists, JobId, ResolvedDestination, UploadEvent};
use rune::Waker;

use crate::contained_panic::{StoppedUnexpectedly, contain_a_panic};
use crate::durable_copy;
use crate::held_crop::{HeldCrop, is_cropped_on_export};
use crate::library;
use crate::metadata::{Marks, SaveCheck, expansion_context};
use crate::send::{
    PlannedFile, PreparedFile, RenderSpec, SendOptions, SendRequest, copy_folder_for,
    discard_prepared_file, metadata_to_transmit, name_with_extension, plan_files, prepare_file,
    render_jpeg_from_a_reduced_decode, save_copy,
};
use crate::state::BatchJobHandle;
use crate::upload::connection_test::TestOutcome;
use crate::view_text::{counted, counted_noun};

const RENDERED_JPEG_QUALITY: u8 = 90;
const WORKERS_STOPPED: &str = "the preparation workers stopped";
const FEWEST_PREPARE_WORKERS: usize = 2;
// each worker holds a decoded photo while it renders, so more workers would spike memory
const MOST_PREPARE_WORKERS: usize = 4;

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
    PlanFailed {
        placeholder: JobId,
        photo: Box<PhotoToPlan>,
        reason: String,
        cancel: CancelFlag,
    },
    PrepareFailed {
        photo: PathBuf,
        file_name: String,
        reason: String,
        target: UploadTarget,
        job: JobId,
        cancel: CancelFlag,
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
        noun: &'static str,
    },
    ExportCancelled {
        file_count: usize,
        noun: &'static str,
    },
    ExportFailed {
        reason: String,
    },
}

impl WorkNotice {
    pub(crate) fn is_from_canceled_work(&self) -> bool {
        let cancel = match self {
            Self::Planned(planned) => &planned.cancel,
            Self::Prepared(prepared) => &prepared.cancel,
            Self::PlanFailed { cancel, .. } | Self::PrepareFailed { cancel, .. } => cancel,
            _ => return false,
        };
        cancel.is_cancelled()
    }

    pub(crate) fn discard(self) {
        if let Self::Prepared(prepared) = self {
            prepared.discard_temporary_file();
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct UploadTarget {
    pub(crate) destination: ResolvedDestination,
    pub(crate) destination_name: String,
    pub(crate) preset_id: Option<String>,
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
    pub(crate) cancel: CancelFlag,
}

impl PreparedUpload {
    pub(crate) fn discard_temporary_file(&self) {
        if self.is_temporary {
            std::fs::remove_file(&self.local_path).ok();
        }
    }
}

#[derive(Clone)]
pub(crate) struct PrepareUpload {
    pub(crate) photo: PathBuf,
    pub(crate) planned: PlannedFile,
    pub(crate) already_prepared: Option<PathBuf>,
    pub(crate) copy_folder: Option<PathBuf>,
    pub(crate) target: UploadTarget,
    pub(crate) job: JobId,
}

#[derive(Clone)]
pub(crate) struct PhotoToPlan {
    pub(crate) record: ImageRecord,
    pub(crate) fields_in_memory: Option<MetadataFields>,
    pub(crate) orientation: Orientation,
    pub(crate) crop: HeldCrop,
    pub(crate) options: Arc<SendOptions>,
    pub(crate) sequence: u32,
    pub(crate) include_sidecar: bool,
    pub(crate) codes: Arc<CodeReplacementSet>,
    pub(crate) target: UploadTarget,
    pub(crate) sent_as: Option<Box<ImageRecord>>,
    pub(crate) joined: Option<Box<Joined>>,
}

#[derive(Clone)]
pub(crate) struct Joined {
    pub(crate) first_half: ImageRecord,
    pub(crate) stem_already_taken: Option<String>,
    pub(crate) tagged: Option<bool>,
}

impl PhotoToPlan {
    pub(crate) fn sent_as(&self) -> &ImageRecord {
        self.sent_as.as_deref().unwrap_or(&self.record)
    }
}

pub(crate) struct PlannedPhoto {
    pub(crate) placeholder: JobId,
    pub(crate) photo: PathBuf,
    pub(crate) files: Vec<PlannedFile>,
    pub(crate) target: UploadTarget,
    pub(crate) copy_folder: Option<PathBuf>,
    pub(crate) cancel: CancelFlag,
    pub(crate) joined: Option<Box<PlannedJoin>>,
}

pub(crate) struct PlannedJoin {
    pub(crate) first_half_alone: Vec<PlannedFile>,
    pub(crate) tagged: bool,
    pub(crate) saves_as_jpeg: bool,
    pub(crate) voice_memo: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct PlanPhoto {
    pub(crate) photo: PhotoToPlan,
    pub(crate) placeholder: JobId,
    pub(crate) cancel: CancelFlag,
    pub(crate) check: SaveCheck,
}

#[derive(Clone)]
pub(crate) struct PrepareFile {
    pub(crate) request: PrepareUpload,
    pub(crate) cancel: CancelFlag,
    pub(crate) check: SaveCheck,
}

#[derive(Clone)]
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

    fn failed(self, reason: String) -> Option<WorkNotice> {
        if self.cancel().is_cancelled() {
            return None;
        }
        Some(match self {
            Self::PlanPhoto(plan) => plan_failed(plan.placeholder, plan.photo, reason, plan.cancel),
            Self::PrepareFile(file) => preparation_failed(file.request, reason, file.cancel),
        })
    }
}

pub(crate) struct ExportEntry {
    pub(crate) source: PathBuf,
    pub(crate) record: ImageRecord,
    pub(crate) orientation: Orientation,
    // None where the export applies no crop.
    pub(crate) crop: Option<HeldCrop>,
    pub(crate) is_scanned: bool,
    pub(crate) rename: Option<String>,
    pub(crate) codes: Arc<CodeReplacementSet>,
    pub(crate) resize: Option<u32>,
    pub(crate) convert_to_srgb: bool,
}

pub(crate) struct ExportRequest {
    pub(crate) folder: PathBuf,
    pub(crate) entries: Vec<ExportEntry>,
    pub(crate) check: SaveCheck,
}

pub(crate) fn relay_queue_events(events: Receiver<UploadEvent>, sink: NoticeSink) {
    for event in events {
        sink.deliver(WorkNotice::Queue(event));
    }
}

pub(crate) fn prepare_worker_limit() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    cores.clamp(FEWEST_PREPARE_WORKERS, MOST_PREPARE_WORKERS)
}

type Prepare = fn(PrepareWork) -> Option<WorkNotice>;

pub(crate) struct PreparePool {
    requests: Option<Sender<PrepareWork>>,
    received: Arc<Mutex<Receiver<PrepareWork>>>,
    workers: Vec<JoinHandle<()>>,
    worker_limit: usize,
    prepare: Prepare,
}

impl PreparePool {
    pub(crate) fn new(worker_limit: usize) -> Self {
        Self::preparing_with(worker_limit, run_prepare_work)
    }

    fn preparing_with(worker_limit: usize, prepare: Prepare) -> Self {
        let (requests, received) = mpsc::channel();
        Self {
            requests: Some(requests),
            received: Arc::new(Mutex::new(received)),
            workers: Vec::new(),
            worker_limit,
            prepare,
        }
    }

    pub(crate) fn submit(&mut self, work: PrepareWork, sink: &NoticeSink) -> Result<(), String> {
        if self.requests.is_none() {
            return Err(WORKERS_STOPPED.to_owned());
        }
        self.start_another_worker_if_below_the_limit(sink)?;
        let sent = self.requests.as_ref().map(|requests| requests.send(work));
        sent.and_then(Result::ok).ok_or(WORKERS_STOPPED.to_owned())
    }

    fn start_another_worker_if_below_the_limit(&mut self, sink: &NoticeSink) -> Result<(), String> {
        if self.workers.len() >= self.worker_limit {
            return Ok(());
        }
        let received = self.received.clone();
        let sink = sink.clone();
        let prepare = self.prepare;
        let started = std::thread::Builder::new()
            .name("upload-prepare".into())
            .spawn(move || prepare_until_stopped(&received, &sink, prepare));
        match started {
            Ok(worker) => self.workers.push(worker),
            Err(failure) if self.workers.is_empty() => {
                return Err(format!("cannot start the preparation worker: {failure}"));
            }
            Err(_) => {}
        }
        Ok(())
    }

    pub(crate) fn stop_and_wait(&mut self) {
        self.requests = None;
        for worker in self.workers.drain(..) {
            worker.join().ok();
        }
    }

    #[cfg(test)]
    pub(crate) fn hold_back_work(&mut self) {
        self.worker_limit = 0;
    }

    #[cfg(test)]
    pub(crate) fn take_held_back_work(&self) -> Vec<PrepareWork> {
        match self.received.lock() {
            Ok(received) => received.try_iter().collect(),
            Err(_) => Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn worker_count(&self) -> usize {
        self.workers.len()
    }
}

fn prepare_until_stopped(
    received: &Mutex<Receiver<PrepareWork>>,
    sink: &NoticeSink,
    prepare: Prepare,
) {
    while let Some(work) = next_work(received) {
        let kept_in_case_it_stops = work.clone();
        let notice = contain_a_panic(|| prepare(work))
            .unwrap_or_else(|stopped| kept_in_case_it_stops.failed(stopped.to_string()));
        if let Some(notice) = notice {
            sink.deliver(notice);
        }
    }
}

fn next_work(received: &Mutex<Receiver<PrepareWork>>) -> Option<PrepareWork> {
    received.lock().ok()?.recv().ok()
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
        photo,
        placeholder,
        check,
        cancel,
    } = plan;
    let read =
        check
            .refuse_unsaved(&photo.record.path)
            .and_then(|()| match &photo.fields_in_memory {
                Some(fields) => Ok((fields.clone(), photo.crop)),
                None => fields_and_crop_of(&photo.record.path, photo.crop),
            });
    let (fields, held_crop) = match read {
        Ok(read) => read,
        Err(reason) => return plan_failed(placeholder, photo, reason, cancel),
    };
    let photo = PhotoToPlan {
        crop: held_crop,
        ..photo
    };
    let joined = match &photo.joined {
        Some(joined) => match plan_the_first_half(&photo, joined, &fields) {
            Ok(planned) => Some(Box::new(planned)),
            Err(reason) => return plan_failed(placeholder, photo, reason, cancel),
        },
        None => None,
    };
    let files = plan_files(&send_request_of(
        &photo,
        &photo.record,
        photo.sent_as(),
        &fields,
    ));
    let copy_folder = copy_folder_for(&photo.options, &photo.sent_as().path);
    WorkNotice::Planned(Box::new(PlannedPhoto {
        placeholder,
        photo: photo.record.path,
        files,
        target: photo.target,
        copy_folder,
        cancel,
        joined,
    }))
}

fn send_request_of<'a>(
    photo: &'a PhotoToPlan,
    record: &'a ImageRecord,
    sent_as: &'a ImageRecord,
    fields: &'a MetadataFields,
) -> SendRequest<'a> {
    SendRequest {
        record,
        sent_as,
        fields,
        orientation: photo.orientation,
        crop: photo.crop.of_file_to_send(&record.path),
        options: &photo.options,
        sequence: photo.sequence,
        include_sidecar: photo.include_sidecar,
        codes: &photo.codes,
        stem_already_taken: (photo.joined.as_ref())
            .and_then(|joined| joined.stem_already_taken.as_deref()),
    }
}

fn plan_the_first_half(
    photo: &PhotoToPlan,
    joined: &Joined,
    fields: &MetadataFields,
) -> Result<PlannedJoin, String> {
    let tagged = match joined.tagged {
        Some(tagged) => tagged,
        None => Marks::of(&metadata_of(&photo.record.path)?).tagged,
    };
    let first_half = &joined.first_half;
    Ok(PlannedJoin {
        first_half_alone: plan_files(&send_request_of(photo, first_half, first_half, fields)),
        tagged,
        saves_as_jpeg: photo.options.saves_as_jpeg(),
        voice_memo: photo.record.voice_memo.clone(),
    })
}

fn plan_failed(
    placeholder: JobId,
    photo: PhotoToPlan,
    reason: String,
    cancel: CancelFlag,
) -> WorkNotice {
    WorkNotice::PlanFailed {
        placeholder,
        photo: Box::new(photo),
        reason,
        cancel,
    }
}

fn prepare_one_file(file: PrepareFile) -> Option<WorkNotice> {
    let PrepareFile {
        request,
        cancel,
        check,
    } = file;
    match check
        .refuse_unsaved(&request.photo)
        .and_then(|()| prepared_file_of(&request))
    {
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
            cancel,
        }))),
        Err(failure) => Some(preparation_failed(request, failure, cancel)),
    }
}

fn preparation_failed(request: PrepareUpload, reason: String, cancel: CancelFlag) -> WorkNotice {
    WorkNotice::PrepareFailed {
        photo: request.photo,
        file_name: request.planned.remote_file_name,
        reason,
        target: request.target,
        job: request.job,
        cancel,
    }
}

fn prepared_file_of(request: &PrepareUpload) -> Result<PreparedFile, String> {
    match &request.already_prepared {
        Some(temporary_file) => Ok(PreparedFile {
            local_path: temporary_file.clone(),
            is_temporary: true,
        }),
        None => prepare_file(&request.planned).map_err(|failure| failure.to_string()),
    }
}

enum ExportOutcome {
    Completed { file_count: usize },
    Cancelled { file_count: usize },
}

type ExportOne = fn(&ExportEntry, &Path) -> Result<(), String>;

pub(crate) fn run_export(request: ExportRequest, sink: NoticeSink, job: BatchJobHandle) {
    run_export_writing_with(export_entry, request, sink, job);
}

pub(crate) fn run_export_writing_with(
    export_one: ExportOne,
    request: ExportRequest,
    sink: NoticeSink,
    job: BatchJobHandle,
) {
    let holds_a_video = request
        .entries
        .iter()
        .any(|entry| is_video_path(&entry.source));
    let noun = counted_noun(holds_a_video);
    let mut finished_count = 0;
    let outcome = contain_a_panic(|| {
        export_each_entry(&request, export_one, |position, entry| {
            finished_count = position;
            announce_entry_unless_cancelled(&job, position, entry)
        })
    })
    .unwrap_or_else(|stopped| Err(stopped_after(stopped, finished_count, noun)));
    match outcome {
        Ok(ExportOutcome::Completed { file_count }) => {
            sink.deliver(WorkNotice::Exported { file_count, noun })
        }
        Ok(ExportOutcome::Cancelled { file_count }) => {
            sink.deliver(WorkNotice::ExportCancelled { file_count, noun })
        }
        Err(reason) => sink.deliver(WorkNotice::ExportFailed { reason }),
    }
    job.finish();
}

fn stopped_after(stopped: StoppedUnexpectedly, finished_count: usize, noun: &str) -> String {
    match finished_count {
        0 => stopped.to_string(),
        _ => format!("{stopped} after {}", counted(finished_count, noun)),
    }
}

fn announce_entry_unless_cancelled(
    job: &BatchJobHandle,
    position: usize,
    entry: &ExportEntry,
) -> ControlFlow<()> {
    if job.is_cancelled() {
        return ControlFlow::Break(());
    }
    job.advance(position, Some(library::file_name(&entry.source)));
    ControlFlow::Continue(())
}

fn export_each_entry(
    request: &ExportRequest,
    export_one: ExportOne,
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
        request.check.refuse_unsaved(&entry.record.path)?;
        export_one(entry, &request.folder)?;
    }
    Ok(ExportOutcome::Completed {
        file_count: request.entries.len(),
    })
}

fn export_entry(entry: &ExportEntry, folder: &Path) -> Result<(), String> {
    let spec = rendering_of(entry, crop_to_cut(entry));
    let wanted_name = exported_name(entry, spec.is_some())?;
    match spec {
        Some(spec) => {
            let jpeg = rendered_jpeg(entry, &spec)?;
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

// why: an export can be asked for before the header or the sidecar has been read
fn crop_to_cut(entry: &ExportEntry) -> Option<Crop> {
    let mut held = entry.crop.filter(|_| is_cropped_on_export(&entry.source))?;
    if !entry.is_scanned && held.stated == CropStatement::Unstated {
        // why: metadata too damaged to read states no crop, and the file can still be copied
        held.stated = metadata_of(&entry.source).map_or(held.stated, |metadata| metadata.crop);
    }
    held.of_file_to_export(&entry.source, entry.resize.is_some())
}

// Whether an entry is rendered, and how, or copied as it is. A video has no picture to render.
fn rendering_of(entry: &ExportEntry, crop: Option<Crop>) -> Option<RenderSpec> {
    let asks_for_another_picture = entry.resize.is_some() || crop.is_some();
    (asks_for_another_picture && !is_video_path(&entry.source)).then_some(RenderSpec {
        quality: RENDERED_JPEG_QUALITY,
        size_limit_bytes: None,
        crop,
        long_edge: entry.resize,
        convert_to_srgb: entry.convert_to_srgb,
        watermark: None,
        orientation: entry.orientation,
    })
}

fn exported_name(entry: &ExportEntry, is_rendered: bool) -> Result<String, String> {
    let template = entry
        .rename
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    let base = match template {
        Some(template) => {
            let fields = fields_of(&entry.source)?;
            let context = expansion_context(&entry.record, &fields);
            let expanded = expand_hot_codes_then_variables(template, &context, &entry.codes);
            usable_file_name(&with_only_file_name_characters(&expanded))
                .unwrap_or_else(|| library::file_name(&entry.source))
        }
        None => library::file_name(&entry.source),
    };
    let extension = source_extension(&entry.source);
    let output_extension = match is_rendered {
        true => "jpg",
        false => &extension,
    };
    Ok(name_with_extension(&base, &extension, output_extension))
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

fn metadata_of(source: &Path) -> Result<PhotoMetadata, String> {
    read_photo_metadata(source).map_err(|failure| {
        format!(
            "cannot read the metadata of {}: {failure}",
            photorig_core::path::display_path(source)
        )
    })
}

fn fields_of(source: &Path) -> Result<MetadataFields, String> {
    metadata_of(source).map(|metadata| metadata.fields)
}

// why: what was not scanned yet is held as unstated, so the file's own word is taken with its fields
fn fields_and_crop_of(source: &Path, held: HeldCrop) -> Result<(MetadataFields, HeldCrop), String> {
    let metadata = metadata_of(source)?;
    let crop = HeldCrop {
        stated: metadata.crop,
        ..held
    };
    Ok((metadata.fields, crop))
}

fn rendered_jpeg(entry: &ExportEntry, spec: &RenderSpec) -> Result<Vec<u8>, String> {
    let metadata =
        metadata_to_transmit(&entry.source, None).map_err(|failure| failure.to_string())?;
    render_jpeg_from_a_reduced_decode(&entry.source, spec, &metadata)
        .map_err(|failure| failure.to_string())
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
    use photorig_meta::{MetadataChange, write_metadata_change};
    use photorig_preview::decode_jpeg;

    use super::*;
    use crate::display_color::tests::{assert_color_at, assert_says_srgb, grey_gamma_2_2_profile};
    use crate::facts::tests::{FRAMED_IN_THE_MIDDLE, dng_framed_in_the_middle};
    use crate::picture_file::tests::png_of;

    fn export_everything(request: &ExportRequest) -> usize {
        let outcome =
            export_each_entry(request, export_entry, |_, _| ControlFlow::Continue(())).unwrap();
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
            preset_id: None,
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
                joined: None,
                record,
                fields_in_memory,
                orientation: Orientation::Normal,
                crop: HeldCrop::default(),
                options: Arc::new(options),
                sequence: 1,
                include_sidecar: false,
                codes: Arc::new(CodeReplacementSet::empty(None)),
                target: a_target(),
                sent_as: None,
            },
            placeholder: JobId(1),
            cancel: cancel.clone(),
            check: SaveCheck::not_needed(),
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

    fn jpeg_whose_metadata_cannot_be_read(folder: &Path) -> PathBuf {
        const START_OF_IMAGE_BYTES: usize = 2;
        const XMP_SIGNATURE: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
        let source = jpeg_source(folder, "a.jpg");
        let mut bytes = std::fs::read(&source).unwrap();
        let payload = [XMP_SIGNATURE, b"<unclosed"].concat();
        let length = (payload.len() + 2) as u16;
        let app1 = [&[0xff, 0xe1][..], &length.to_be_bytes(), &payload].concat();
        bytes.splice(START_OF_IMAGE_BYTES..START_OF_IMAGE_BYTES, app1);
        std::fs::write(&source, bytes).unwrap();
        source
    }

    #[test]
    fn a_photo_whose_metadata_cannot_be_read_is_not_planned_for_sending() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_whose_metadata_cannot_be_read(folder.path());
        let work = plan_work_renamed_by_headline(&source, None, &CancelFlag::default());

        let notice = run_prepare_work(work);

        assert!(matches!(
            notice,
            Some(WorkNotice::PlanFailed { reason, .. })
                if reason.contains("cannot read the metadata")
        ));
    }

    #[test]
    fn a_photo_whose_metadata_cannot_be_read_fails_the_export() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_whose_metadata_cannot_be_read(folder.path());
        for (rename, resize) in [(Some("{headline}"), None), (None, Some(100))] {
            let request = ExportRequest {
                folder: folder.path().join("out"),
                entries: vec![ExportEntry {
                    rename: rename.map(str::to_owned),
                    resize,
                    ..copy_entry(&source)
                }],
                check: SaveCheck::not_needed(),
            };

            let outcome =
                export_each_entry(&request, export_entry, |_, _| ControlFlow::Continue(()));

            assert!(matches!(
                outcome,
                Err(reason) if reason.contains("cannot read the metadata")
            ));
        }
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

    fn render_work_for(source: &Path, job: u64) -> PrepareWork {
        let content = crate::send::Content::Rendered {
            spec: crate::send::RenderSpec {
                quality: 90,
                size_limit_bytes: None,
                crop: None,
                long_edge: None,
                convert_to_srgb: false,
                watermark: None,
                orientation: Orientation::Normal,
            },
            template: None,
        };
        PrepareWork::PrepareFile(Box::new(PrepareFile {
            request: PrepareUpload {
                photo: source.to_owned(),
                planned: PlannedFile {
                    source: source.to_owned(),
                    metadata_source: None,
                    content,
                    remote_file_name: library::file_name(source),
                },
                already_prepared: None,
                copy_folder: None,
                target: a_target(),
                job: JobId(job),
            },
            cancel: CancelFlag::default(),
            check: SaveCheck::not_needed(),
        }))
    }

    fn a_sink_with_its_notices() -> (NoticeSink, Arc<Mutex<Vec<WorkNotice>>>) {
        let notices = Arc::new(Mutex::new(Vec::new()));
        (NoticeSink::new(notices.clone(), None), notices)
    }

    #[test]
    fn the_pool_prepares_every_photo_and_a_photo_that_fails_does_not_stop_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let (sink, notices) = a_sink_with_its_notices();
        let mut pool = PreparePool::new(3);
        let missing = folder.path().join("missing.jpg");
        let sources: Vec<PathBuf> = (1..=5)
            .map(|number| jpeg_source(folder.path(), &format!("{number}.jpg")))
            .chain([missing])
            .collect();

        for (job, source) in sources.iter().enumerate() {
            pool.submit(render_work_for(source, job as u64), &sink)
                .unwrap();
        }
        pool.stop_and_wait();

        let delivered = std::mem::take(&mut *notices.lock().unwrap());
        let mut prepared_jobs = Vec::new();
        let mut failed_jobs = Vec::new();
        for notice in delivered {
            match notice {
                WorkNotice::Prepared(prepared) => {
                    assert!(prepared.local_path.is_file());
                    prepared.discard_temporary_file();
                    prepared_jobs.push(prepared.job.0);
                }
                WorkNotice::PrepareFailed { job, .. } => failed_jobs.push(job.0),
                _ => panic!("only preparation notices"),
            }
        }
        prepared_jobs.sort();
        assert_eq!(prepared_jobs, [0, 1, 2, 3, 4]);
        assert_eq!(failed_jobs, [5]);
    }

    #[test]
    fn a_preparation_that_panics_fails_its_file_and_the_worker_takes_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "1.jpg");
        let (sink, notices) = a_sink_with_its_notices();
        let mut pool = PreparePool::preparing_with(1, |work| {
            if let PrepareWork::PrepareFile(file) = &work {
                assert_ne!(file.request.job, JobId(0), "preparing fails");
            }
            run_prepare_work(work)
        });

        for job in 0..2 {
            pool.submit(render_work_for(&source, job), &sink).unwrap();
        }
        pool.stop_and_wait();

        let delivered = std::mem::take(&mut *notices.lock().unwrap());
        let [
            WorkNotice::PrepareFailed { job, reason, .. },
            WorkNotice::Prepared(next),
        ] = delivered.as_slice()
        else {
            panic!("a failure and then a prepared file");
        };
        next.discard_temporary_file();
        assert_eq!((job.0, next.job.0), (0, 1));
        assert_eq!(reason, "the work stopped unexpectedly");
    }

    #[test]
    fn the_pool_starts_a_worker_per_waiting_file_up_to_its_limit() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "1.jpg");
        let (sink, notices) = a_sink_with_its_notices();
        let mut pool = PreparePool::new(3);

        for job in 0..2 {
            pool.submit(render_work_for(&source, job), &sink).unwrap();
        }
        assert_eq!(pool.worker_count(), 2);
        for job in 2..6 {
            pool.submit(render_work_for(&source, job), &sink).unwrap();
        }
        assert_eq!(pool.worker_count(), 3);

        pool.stop_and_wait();
        for notice in std::mem::take(&mut *notices.lock().unwrap()) {
            if let WorkNotice::Prepared(prepared) = notice {
                prepared.discard_temporary_file();
            }
        }
        assert_eq!(pool.worker_count(), 0);
    }

    #[test]
    fn a_stopped_pool_refuses_more_work() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "1.jpg");
        let (sink, _notices) = a_sink_with_its_notices();
        let mut pool = PreparePool::new(2);
        pool.stop_and_wait();

        assert!(pool.submit(render_work_for(&source, 1), &sink).is_err());
    }

    #[test]
    fn the_worker_limit_follows_the_cores_but_stays_between_two_and_four() {
        assert!((FEWEST_PREPARE_WORKERS..=MOST_PREPARE_WORKERS).contains(&prepare_worker_limit()));
    }

    #[test]
    fn a_dot_in_an_exported_name_is_not_mistaken_for_an_extension() {
        let folder = tempfile::tempdir().unwrap();
        let jpeg = jpeg_source(folder.path(), "a.jpg");
        let name = |source: &Path, rename: Option<&str>, resize: Option<u32>| {
            let entry = ExportEntry {
                source: source.to_owned(),
                record: crate::state::tests::record_named("a"),
                orientation: Orientation::Normal,
                crop: None,
                is_scanned: true,
                rename: rename.map(str::to_owned),
                codes: Arc::new(CodeReplacementSet::empty(None)),
                resize,
                convert_to_srgb: false,
            };
            exported_name(&entry, resize.is_some()).unwrap()
        };

        for resize in [None, Some(24)] {
            assert_eq!(name(&jpeg, Some("J. Doe"), resize), "J. Doe.jpg");
            assert_eq!(name(&jpeg, Some("J. Smith"), resize), "J. Smith.jpg");
            assert_eq!(name(&jpeg, Some("final.jpg"), resize), "final.jpg");
        }
        assert_eq!(name(Path::new("DSC_1.NEF"), None, Some(24)), "DSC_1.jpg");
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
                    crop: None,
                    is_scanned: true,
                    rename: Some("{filenamebase}-copy".into()),
                    codes: Arc::new(CodeReplacementSet::empty(None)),
                    resize: None,
                    convert_to_srgb: false,
                },
                ExportEntry {
                    source: source.clone(),
                    record: crate::state::tests::record_named("a"),
                    orientation: Orientation::Normal,
                    crop: None,
                    is_scanned: true,
                    rename: None,
                    codes: Arc::new(CodeReplacementSet::empty(None)),
                    resize: Some(24),
                    convert_to_srgb: false,
                },
            ],
            check: SaveCheck::not_needed(),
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
                convert_to_srgb: false,
                ..copy_entry(&source)
            }],
            check: SaveCheck::not_needed(),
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

    #[test]
    fn an_adobe_rgb_photo_exported_with_convert_to_srgb_is_srgb_throughout() {
        use crate::display_color::tests::{
            ADOBE_RGB_STORED_SHOWN_IN_SRGB, assert_color_at, assert_says_srgb, solid_jpeg,
        };
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.jpg");
        std::fs::write(&source, solid_jpeg(photorig_meta::ExifColorSpace::AdobeRgb)).unwrap();
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![ExportEntry {
                resize: Some(64),
                convert_to_srgb: true,
                ..copy_entry(&source)
            }],
            check: SaveCheck::not_needed(),
        };

        export_everything(&request);

        let exported = std::fs::read(request.folder.join("a.jpg")).unwrap();
        assert_color_at(&exported, 32, 24, ADOBE_RGB_STORED_SHOWN_IN_SRGB);
        assert_says_srgb(&exported);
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
            crop: None,
            is_scanned: true,
            rename: None,
            codes: Arc::new(CodeReplacementSet::empty(None)),
            resize: None,
            convert_to_srgb: false,
        }
    }

    #[test]
    fn exporting_a_heif_resized_says_that_its_picture_is_hevc() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.HIF");
        std::fs::write(&source, crate::facts::tests::BARE_HEIF).unwrap();
        let entry = ExportEntry {
            resize: Some(24),
            ..copy_entry(&source)
        };

        let failure = export_entry(&entry, &folder.path().join("out")).unwrap_err();

        assert_eq!(
            failure,
            format!(
                "cannot decode {}: its picture is HEVC (HEIF), which PhotoRig can't open",
                photorig_core::path::display_path(&source)
            )
        );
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
            check: SaveCheck::not_needed(),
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
        export_each_entry(request, export_entry, |position, _| {
            match position < allowed {
                true => ControlFlow::Continue(()),
                false => ControlFlow::Break(()),
            }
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
            check: SaveCheck::not_needed(),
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
            check: SaveCheck::not_needed(),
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
            check: SaveCheck::not_needed(),
        };
        let mut reported = Vec::new();

        export_each_entry(&request, export_entry, |position, _| {
            reported.push(position);
            ControlFlow::Continue(())
        })
        .unwrap();

        assert_eq!(reported, [0, 1]);
    }

    #[test]
    fn a_resized_export_copies_a_video_as_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.MOV");
        std::fs::write(&source, b"video").unwrap();
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![ExportEntry {
                resize: Some(24),
                ..copy_entry(&source)
            }],
            check: SaveCheck::not_needed(),
        };

        export_everything(&request);

        assert_eq!(
            std::fs::read(request.folder.join("a.MOV")).unwrap(),
            b"video"
        );
    }

    #[test]
    fn exporting_again_adds_numbered_copies_for_resized_files_too() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        let resized = ExportEntry {
            resize: Some(24),
            convert_to_srgb: false,
            ..copy_entry(&source)
        };
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![resized],
            check: SaveCheck::not_needed(),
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
            convert_to_srgb: false,
            ..copy_entry(&source)
        };
        let request = ExportRequest {
            folder: folder.path().join("out"),
            entries: vec![entry],
            check: SaveCheck::not_needed(),
        };
        export_everything(&request);
        std::fs::read(request.folder.join("a.jpg")).unwrap()
    }

    const QUADRANT_COLORS: [[u8; 3]; 4] = [[220, 0, 0], [0, 220, 0], [0, 0, 220], [220, 220, 220]];

    fn jpeg_of_four_colored_quarters(folder: &Path) -> PathBuf {
        let (width, height) = (640, 480);
        let pixels = (0..height)
            .flat_map(|row| (0..width).map(move |column| (row, column)))
            .flat_map(|(row, column)| {
                let quarter = 2 * usize::from(row >= height / 2) + usize::from(column >= width / 2);
                let [red, green, blue] = QUADRANT_COLORS[quarter];
                [red, green, blue, 255]
            })
            .collect();
        let picture = photorig_preview::RgbaImage {
            width,
            height,
            pixels,
        };
        let source = folder.join("a.jpg");
        std::fs::write(
            &source,
            photorig_preview::encode_jpeg(&picture, 95).unwrap(),
        )
        .unwrap();
        source
    }

    fn cropped_entry(source: &Path, edges: [f32; 4], resize: Option<u32>) -> ExportEntry {
        let [left, top, right, bottom] = edges;
        ExportEntry {
            crop: Some(HeldCrop {
                stated: CropStatement::Cropped(Crop {
                    left,
                    top,
                    right,
                    bottom,
                    angle_degrees: 0.0,
                }),
                camera: None,
            }),
            resize,
            ..copy_entry(source)
        }
    }

    fn exported(entry: ExportEntry) -> photorig_preview::RgbaImage {
        let out = tempfile::tempdir().unwrap();
        export_entry(&entry, out.path()).unwrap();
        let written = std::fs::read_dir(out.path()).unwrap().next().unwrap();
        let written = written.unwrap().path();
        assert_eq!(written.extension().unwrap(), "jpg");
        decode_jpeg(&std::fs::read(written).unwrap(), None).unwrap()
    }

    #[test]
    fn a_cropped_export_is_the_cropped_part_at_the_asked_size_as_the_photo_is_turned() {
        const RED: usize = 0;
        const BLUE: usize = 2;
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_of_four_colored_quarters(folder.path());
        let left_half = [0.0, 0.0, 0.5, 1.0];
        let top_left_sixteenth = [0.0, 0.0, 0.25, 0.25];
        // Orientation, crop, resize, size, and the colors expected near two opposite corners.
        let cases = [
            (
                Orientation::Normal,
                left_half,
                None,
                (320, 480),
                [RED, BLUE],
            ),
            (
                Orientation::Rotate90,
                left_half,
                None,
                (480, 320),
                [BLUE, RED],
            ),
            (
                Orientation::Rotate90,
                left_half,
                Some(240),
                (240, 160),
                [BLUE, RED],
            ),
            (
                Orientation::Normal,
                top_left_sixteenth,
                Some(100),
                (100, 75),
                [RED, RED],
            ),
        ];

        for (orientation, edges, resize, size, colors) in cases {
            let entry = ExportEntry {
                orientation,
                ..cropped_entry(&source, edges, resize)
            };

            let picture = exported(entry);

            assert_eq!(
                (picture.width, picture.height),
                size,
                "{orientation:?} {resize:?}"
            );
            let corners = [(4, 4), (size.0 - 5, size.1 - 5)];
            for ((column, row), color) in corners.into_iter().zip(colors) {
                let offset = ((row * size.0 + column) * 4) as usize;
                for (channel, &wanted) in QUADRANT_COLORS[color].iter().enumerate() {
                    let written = picture.pixels[offset + channel];
                    assert!(
                        written.abs_diff(wanted) < 40,
                        "{orientation:?} {column},{row}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_photo_exported_before_it_is_read_is_cut_as_its_files_say() {
        let folder = tempfile::tempdir().unwrap();
        let framed = folder.path().join("a.DNG");
        let removed = folder.path().join("b.DNG");
        for dng in [&framed, &removed] {
            std::fs::write(dng, dng_framed_in_the_middle(1)).unwrap();
        }
        let no_crop = PhotoMetadata {
            crop: CropStatement::NoCrop,
            ..PhotoMetadata::default()
        };
        let removal = MetadataChange::between(&PhotoMetadata::default(), &no_crop);
        write_metadata_change(&removed, &removal).unwrap();
        let unread = |source: &Path| ExportEntry {
            crop: Some(HeldCrop::default()),
            is_scanned: false,
            resize: Some(600),
            ..copy_entry(source)
        };

        let size_of = |source: &Path| {
            let picture = exported(unread(source));
            (picture.width, picture.height)
        };

        assert_eq!(size_of(&framed), (360, 320));
        assert_eq!(size_of(&removed), (600, 400));
    }

    #[test]
    fn a_raw_only_the_camera_framed_is_copied_unchanged_without_resize() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.DNG");
        std::fs::write(&source, dng_framed_in_the_middle(1)).unwrap();
        let out = tempfile::tempdir().unwrap();
        let framed = ExportEntry {
            crop: Some(HeldCrop {
                camera: Some(FRAMED_IN_THE_MIDDLE),
                ..HeldCrop::default()
            }),
            ..copy_entry(&source)
        };

        export_entry(&framed, out.path()).unwrap();

        let copied = std::fs::read(out.path().join("a.DNG")).unwrap();
        assert_eq!(copied, dng_framed_in_the_middle(1));
    }

    #[test]
    fn a_photo_whose_metadata_is_damaged_is_still_copied() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.NEF");
        std::fs::write(&source, b"raw bytes").unwrap();
        std::fs::write(folder.path().join("a.xmp"), b"<x:xmpmeta").unwrap();
        assert!(read_photo_metadata(&source).is_err());
        let out = tempfile::tempdir().unwrap();
        let unscanned = ExportEntry {
            crop: Some(HeldCrop::default()),
            is_scanned: false,
            ..copy_entry(&source)
        };

        export_entry(&unscanned, out.path()).unwrap();

        assert_eq!(
            std::fs::read(out.path().join("a.NEF")).unwrap(),
            b"raw bytes"
        );
    }

    // The smallest preview of a NEF is a letterboxed thumbnail, which a crop must not be cut from.
    #[test]
    fn a_cropped_raw_sample_is_cut_from_a_preview_of_the_whole_frame() {
        let Some(samples) = std::env::var_os("PHOTORIG_RAW_SAMPLES") else {
            return;
        };
        for sample in std::fs::read_dir(Path::new(&samples).join("nef")).unwrap() {
            let source = sample.unwrap().path();
            let file = photorig_preview::RawFile::open(&source).unwrap();
            let whole = file.info.full_jpeg().unwrap();
            let (width, height) = (whole.width, whole.height);
            let top_half = [0.0, 0.0, 1.0, 0.5];

            let full = exported(cropped_entry(&source, top_half, None));
            let small = exported(cropped_entry(&source, top_half, Some(150)));

            assert_eq!(full.width, width, "{source:?}");
            assert!(full.height.abs_diff(height / 2) <= 1, "{source:?}");
            let expected_height = (150 * height).div_ceil(2 * width);
            assert_eq!(small.width, 150, "{source:?}");
            assert!(small.height.abs_diff(expected_height) <= 1, "{source:?}");
        }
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
    fn a_hot_codes_value_in_an_export_name_stays_inside_the_export_folder() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");
        for (value, expected) in [("AC/DC", "AC_DC.jpg"), ("\\up", "_up.jpg"), ("..", "a.jpg")] {
            let declared = format!("//##\tband\n//??\t{value}");
            let table = photorig_meta::parse_code_replacement_file(&declared);
            let entry = ExportEntry {
                codes: Arc::new(CodeReplacementSet::merged(&[table], None, None)),
                ..entry_renamed(&source, "[band]")
            };

            assert_eq!(exported_name(&entry, false).unwrap(), expected, "{value}");
        }
    }

    #[test]
    fn a_rename_with_path_separators_stays_one_file_name() {
        let folder = tempfile::tempdir().unwrap();
        let source = jpeg_source(folder.path(), "a.jpg");

        let name = exported_name(
            &entry_renamed(&source, "{date:%Y/%m/%d}-{filenamebase}"),
            false,
        )
        .unwrap();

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
            check: SaveCheck::not_needed(),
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

        for expanding_to_no_name in ["{photofolder}", "..", "."] {
            let entry = entry_renamed(&source, expanding_to_no_name);
            assert_eq!(exported_name(&entry, false).unwrap(), "a.jpg");
        }
    }

    #[test]
    fn exporting_a_grey_png_resized_gives_an_srgb_jpeg_of_that_size() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.png");
        let profile = Some(grey_gamma_2_2_profile());
        std::fs::write(&source, png_of((48, 32), &[32], profile, None)).unwrap();
        let out = folder.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        let entry = ExportEntry {
            resize: Some(24),
            ..copy_entry(&source)
        };

        export_entry(&entry, &out).unwrap();

        let exported = std::fs::read(out.join("a.jpg")).unwrap();
        assert_eq!(decoded_size(&exported), (24, 16));
        assert_color_at(&exported, 0, 0, [26; 3]);
        assert_says_srgb(&exported);
    }

    fn decoded_size(jpeg: &[u8]) -> (u32, u32) {
        let image = decode_jpeg(jpeg, None).unwrap();
        (image.width, image.height)
    }
}
