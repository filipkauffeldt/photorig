use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cull_core::{ImageRecord, MetadataFields, Orientation};
use cull_meta::{embed_metadata, encode_iim, expand_variables, packet_for, read_photo_metadata};
use cull_preview::{NefFile, RgbaImage, decode_jpeg, orient};
use cull_transfer::{ResolvedDestination, UploadEvent};
use rune::Waker;

use crate::facts::{is_jpeg, jpeg_exif};
use crate::metadata::expansion_context;
use crate::upload::connection_test::TestOutcome;

const RESIZED_JPEG_QUALITY: u8 = 90;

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
    Prepared(PreparedUpload),
    PrepareFailed {
        photo: usize,
        file_name: String,
        reason: String,
    },
    ConnectionTested {
        preset: String,
        outcome: TestOutcome,
    },
    Exported {
        file_count: usize,
    },
    ExportFailed {
        reason: String,
    },
}

pub(crate) struct PreparedUpload {
    pub(crate) photo: usize,
    pub(crate) destination: ResolvedDestination,
    pub(crate) destination_name: String,
    pub(crate) local_path: PathBuf,
    pub(crate) remote_file_name: Option<String>,
}

pub(crate) struct PrepareUpload {
    pub(crate) photo: usize,
    pub(crate) source: PathBuf,
    pub(crate) long_edge: u32,
    pub(crate) remote_file_name: Option<String>,
    pub(crate) destination: ResolvedDestination,
    pub(crate) destination_name: String,
}

pub(crate) struct ExportEntry {
    pub(crate) source: PathBuf,
    pub(crate) record: ImageRecord,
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
) -> Option<(Sender<PrepareUpload>, JoinHandle<()>)> {
    let (requests, received) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("upload-prepare".into())
        .spawn(move || prepare_each(received, sink))
        .ok()?;
    Some((requests, worker))
}

fn prepare_each(requests: Receiver<PrepareUpload>, sink: NoticeSink) {
    for request in requests {
        let prepared_path = prepared_file_path();
        match write_resized_jpeg(&request.source, request.long_edge, &prepared_path) {
            Ok(()) => sink.deliver(WorkNotice::Prepared(PreparedUpload {
                photo: request.photo,
                destination: request.destination,
                destination_name: request.destination_name,
                local_path: prepared_path,
                remote_file_name: request.remote_file_name,
            })),
            Err(reason) => sink.deliver(WorkNotice::PrepareFailed {
                photo: request.photo,
                file_name: file_name_of(&request.source),
                reason,
            }),
        }
    }
}

const MOST_NAME_ATTEMPTS: u32 = 10_000;

static PREPARED_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn prepared_file_path() -> PathBuf {
    let sequence = PREPARED_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    prepared_directory().join(format!("resized-{sequence}.jpg"))
}

fn prepared_directory() -> PathBuf {
    std::env::temp_dir().join("culling-experiment-uploads")
}

pub(crate) fn run_export(request: ExportRequest, sink: NoticeSink) {
    let outcome = export_each_entry(&request);
    match outcome {
        Ok(file_count) => sink.deliver(WorkNotice::Exported { file_count }),
        Err(reason) => sink.deliver(WorkNotice::ExportFailed { reason }),
    }
}

fn export_each_entry(request: &ExportRequest) -> Result<usize, String> {
    std::fs::create_dir_all(&request.folder).map_err(export_failure(&request.folder))?;
    let mut exported = 0;
    for entry in &request.entries {
        export_entry(entry, &request.folder)?;
        exported += 1;
    }
    Ok(exported)
}

fn export_entry(entry: &ExportEntry, folder: &Path) -> Result<(), String> {
    let wanted_name = exported_name(entry);
    match entry.resize {
        Some(long_edge) => {
            let jpeg = resized_jpeg_with_metadata(&entry.source, long_edge)?;
            let (file, target) = create_without_overwriting(folder, &wanted_name)?;
            write_all_or_remove(file, &target, |file| file.write_all(&jpeg))
        }
        None => {
            let mut source = std::fs::File::open(&entry.source)
                .map_err(|failure| read_failure(&entry.source, failure.to_string()))?;
            let (file, target) = create_without_overwriting(folder, &wanted_name)?;
            write_all_or_remove(file, &target, |file| {
                std::io::copy(&mut source, file).map(drop)
            })
        }
    }
}

fn create_without_overwriting(
    folder: &Path,
    wanted_name: &str,
) -> Result<(std::fs::File, PathBuf), String> {
    for attempt in 0..MOST_NAME_ATTEMPTS {
        let target = folder.join(name_for_attempt(wanted_name, attempt));
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target);
        match created {
            Ok(file) => return Ok((file, target)),
            Err(failure) if failure.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(failure) => return Err(export_failure(&target)(failure)),
        }
    }
    Err(format!(
        "no free name for {wanted_name} in {}",
        cull_core::path::display_path(folder)
    ))
}

fn name_for_attempt(wanted_name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return wanted_name.to_owned();
    }
    let path = Path::new(wanted_name);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    match path.extension() {
        Some(extension) => format!("{stem}_{attempt}.{}", extension.to_string_lossy()),
        None => format!("{stem}_{attempt}"),
    }
}

fn write_all_or_remove(
    mut file: std::fs::File,
    target: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<(), String> {
    write(&mut file).map_err(|failure| {
        drop(file);
        let _ = std::fs::remove_file(target);
        write_failure(target)(failure)
    })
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
            expand_variables(template, &expansion_context(&entry.record, &fields)).text
        }
        None => file_name_of(&entry.source),
    };
    match entry.resize {
        Some(_) => as_jpeg_name(&base),
        None => with_extension(&base, &source_extension(&entry.source)),
    }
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

fn write_resized_jpeg(source: &Path, long_edge: u32, target: &Path) -> Result<(), String> {
    let jpeg = resized_jpeg_with_metadata(source, long_edge)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(write_failure(target))?;
    }
    std::fs::write(target, jpeg).map_err(write_failure(target))
}

fn resized_jpeg_with_metadata(source: &Path, long_edge: u32) -> Result<Vec<u8>, String> {
    let pixels = upright_pixels(source, long_edge)?;
    let encoded = cull_preview::encode_jpeg(&pixels, RESIZED_JPEG_QUALITY).map_err(|failure| {
        format!(
            "cannot encode {}: {failure}",
            cull_core::path::display_path(source)
        )
    })?;
    let metadata = read_photo_metadata(source).unwrap_or_default();
    let embed = cull_meta::JpegMetadataEmbed {
        xmp_packet: packet_for(&metadata).into_bytes(),
        iim_block: encode_iim(&metadata.fields).unwrap_or_default(),
    };
    let mut embedded = Vec::new();
    embed_metadata(&mut &encoded[..], &mut embedded, &embed)
        .map_err(|failure| format!("cannot embed metadata: {failure}"))?;
    Ok(embedded)
}

fn upright_pixels(source: &Path, long_edge: u32) -> Result<RgbaImage, String> {
    if is_jpeg(source) {
        let bytes =
            std::fs::read(source).map_err(|failure| read_failure(source, failure.to_string()))?;
        let orientation = jpeg_exif(&bytes).map_or(Orientation::Normal, |info| info.orientation);
        let stored = decode_jpeg(&bytes, Some(long_edge))
            .map_err(|failure| read_failure(source, failure.to_string()))?;
        return Ok(orient(stored, orientation));
    }
    let mut file =
        NefFile::open(source).map_err(|failure| read_failure(source, failure.to_string()))?;
    file.render(long_edge)
        .map_err(|failure| read_failure(source, failure.to_string()))
}

fn read_failure(path: &Path, message: String) -> String {
    format!(
        "cannot read {}: {message}",
        cull_core::path::display_path(path)
    )
}

fn write_failure(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |failure| {
        format!(
            "cannot write {}: {failure}",
            cull_core::path::display_path(path)
        )
    }
}

fn export_failure(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |failure| {
        format!(
            "cannot write {}: {failure}",
            cull_core::path::display_path(path)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    rename: Some("{filenamebase}-copy".into()),
                    resize: None,
                },
                ExportEntry {
                    source: source.clone(),
                    record: crate::state::tests::record_named("a"),
                    rename: None,
                    resize: Some(24),
                },
            ],
        };

        let exported = export_each_entry(&request).unwrap();

        assert_eq!(exported, 2);
        assert_eq!(
            std::fs::read(request.folder.join("a-copy.jpg")).unwrap(),
            std::fs::read(&source).unwrap()
        );
        let resized = std::fs::read(request.folder.join("a.jpg")).unwrap();
        let decoded = decode_jpeg(&resized, None).unwrap();
        assert_eq!(decoded.width.max(decoded.height), 24);
        assert!(
            cull_meta::read_jpeg_segments(&mut &resized[..])
                .unwrap()
                .xmp_packet()
                .is_some()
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

        let exported = export_each_entry(&request).unwrap();

        assert_eq!(exported, 2);
        assert_eq!(
            std::fs::read(out.join("a.jpg")).unwrap(),
            b"someone else's file"
        );
        let original = std::fs::read(&source).unwrap();
        assert_eq!(std::fs::read(out.join("a_1.jpg")).unwrap(), original);
        assert_eq!(std::fs::read(out.join("a_2.jpg")).unwrap(), original);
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

        export_each_entry(&request).unwrap();
        let first = std::fs::read(request.folder.join("a.jpg")).unwrap();
        export_each_entry(&request).unwrap();

        assert_eq!(std::fs::read(request.folder.join("a.jpg")).unwrap(), first);
        assert!(request.folder.join("a_1.jpg").is_file());
    }

    #[test]
    fn a_numbered_name_keeps_the_extension_and_a_bare_name_gains_a_suffix() {
        assert_eq!(name_for_attempt("a.NEF", 0), "a.NEF");
        assert_eq!(name_for_attempt("a.NEF", 3), "a_3.NEF");
        assert_eq!(name_for_attempt("notes", 2), "notes_2");
    }
}
