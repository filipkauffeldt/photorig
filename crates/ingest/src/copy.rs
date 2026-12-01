use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local, NaiveDateTime};
use cull_core::{ImageId, ImageRecord, Rating, SourceInfo};
use xxhash_rust::xxh3::xxh3_64;

use crate::capture::{CaptureFacts, read_capture_facts};
use crate::destination::{
    OutputFile, ReservedStems, StemState, file_path, inspect_stem, publish_missing_files, stem_key,
};
use crate::ledger::{FileKey, Ledger};
use crate::listing::{Shot, SourceFile};
use crate::naming::{Layout, NameValues};
use crate::{Card, FileForMetadata, IngestError, MetadataOutput, MetadataWriter};

const MAX_NAME_ATTEMPTS: u32 = 10_000;

pub(crate) struct CopySettings {
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) layout: Layout,
    pub(crate) verify: bool,
    pub(crate) metadata: Option<MetadataWriter>,
    pub(crate) preview_long_edge: u32,
}

pub(crate) struct CopyContext {
    pub(crate) settings: CopySettings,
    pub(crate) ledger: Ledger,
    pub(crate) reserved_stems: ReservedStems,
}

#[derive(Debug, Clone)]
pub(crate) struct PendingShot {
    pub(crate) id: ImageId,
    pub(crate) shot: Shot,
    pub(crate) keys: Vec<FileKey>,
    pub(crate) sequence_number: u32,
    pub(crate) skip_reason: Option<SkipReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkipReason {
    AlreadyIngested,
    UnsupportedMedia,
}

impl SkipReason {
    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::AlreadyIngested => "already ingested",
            Self::UnsupportedMedia => "not a photo, not copied",
        }
    }
}

#[derive(Debug)]
pub(crate) struct ShotBytes {
    pub(crate) primary: Vec<u8>,
    pub(crate) companion: Option<Vec<u8>>,
}

impl ShotBytes {
    fn files(&self) -> impl Iterator<Item = &[u8]> {
        std::iter::once(self.primary.as_slice()).chain(self.companion.as_deref())
    }
}

#[derive(Debug)]
pub(crate) struct CopiedShot {
    pub(crate) record: ImageRecord,
    pub(crate) preview_jpeg: Option<Vec<u8>>,
}

struct PreparedOutputs<'a> {
    record: ImageRecord,
    files: Vec<OutputFile<'a>>,
    sidecar: Option<OutputFile<'static>>,
}

struct ClaimedName<'a> {
    folder: PathBuf,
    stem: String,
    key: String,
    outputs: PreparedOutputs<'a>,
}

pub(crate) fn copy_shot(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    bytes: &ShotBytes,
) -> Result<CopiedShot, IngestError> {
    let shot = read_shot_facts(context, card, pending, bytes);
    let claimed = claim_free_name(&shot)?;
    let record = write_claimed_name(&shot, claimed)?;
    Ok(CopiedShot {
        record,
        preview_jpeg: shot.facts.preview_jpeg,
    })
}

struct ShotInMemory<'a> {
    context: &'a CopyContext,
    card: &'a Card,
    pending: &'a PendingShot,
    bytes: &'a ShotBytes,
    source_hashes: Vec<u64>,
    facts: CaptureFacts,
}

fn read_shot_facts<'a>(
    context: &'a CopyContext,
    card: &'a Card,
    pending: &'a PendingShot,
    bytes: &'a ShotBytes,
) -> ShotInMemory<'a> {
    ShotInMemory {
        context,
        card,
        pending,
        bytes,
        source_hashes: bytes.files().map(xxh3_64).collect(),
        facts: read_capture_facts(
            pending.shot.primary.kind,
            &bytes.primary,
            context.settings.preview_long_edge,
        ),
    }
}

fn claim_free_name<'a>(shot: &ShotInMemory<'a>) -> Result<ClaimedName<'a>, IngestError> {
    let original_stem = shot.pending.shot.primary.stem();
    let values = NameValues {
        captured: capture_time_or_modification_time(&shot.facts, &shot.pending.shot.primary),
        camera: shot
            .facts
            .info
            .as_ref()
            .and_then(|info| info.camera.model.as_deref()),
        card: shot.card.label(),
        sequence_number: shot.pending.sequence_number,
        original_stem: &original_stem,
    };
    let folder = shot.context.settings.layout.relative_folder(&values);
    let wanted_stem = shot.context.settings.layout.file_stem(&values);
    let reserved_stems = &shot.context.reserved_stems;

    for attempt in 0..MAX_NAME_ATTEMPTS {
        let stem = stem_for_attempt(&wanted_stem, attempt);
        let key = stem_key(&shot.context.settings.roots[0], &folder, &stem);
        if !reserved_stems.try_reserve(&key) {
            continue;
        }
        match prepare_if_usable(shot, &folder, &stem, &key) {
            Ok(Some(outputs)) => {
                return Ok(ClaimedName {
                    folder,
                    stem,
                    key,
                    outputs,
                });
            }
            Ok(None) => reserved_stems.release(&key),
            Err(failure) => {
                reserved_stems.release(&key);
                return Err(failure);
            }
        }
    }
    Err(IngestError::NoFreeName(wanted_stem))
}

fn prepare_if_usable<'a>(
    shot: &ShotInMemory<'a>,
    folder: &Path,
    stem: &str,
    key: &str,
) -> Result<Option<PreparedOutputs<'a>>, IngestError> {
    let outputs = prepare_outputs(shot, folder, stem)?;
    let state = inspect_stem(&shot.context.settings.roots, folder, stem, &outputs.files)?;
    let is_usable = match state {
        StemState::Vacant => true,
        StemState::HoldsSameContent => is_left_over_from_an_interrupted_run(shot, key)?,
        StemState::Occupied => false,
    };
    Ok(is_usable.then_some(outputs))
}

fn is_left_over_from_an_interrupted_run(
    shot: &ShotInMemory,
    stem_key: &str,
) -> Result<bool, IngestError> {
    let is_owned_by_another_file = shot
        .context
        .ledger
        .is_stem_owned_by_other_files(stem_key, &shot.pending.keys)?;
    Ok(!is_owned_by_another_file)
}

fn prepare_outputs<'a>(
    shot: &ShotInMemory<'a>,
    folder: &Path,
    stem: &str,
) -> Result<PreparedOutputs<'a>, IngestError> {
    let directory = shot.context.settings.roots[0].join(folder);
    let mut record = describe_record(shot, &directory, stem);
    let mut files = Vec::new();
    let mut sidecar = None;
    let sources = shot.pending.shot.files().zip(shot.bytes.files());
    for ((source, file_bytes), &source_hash) in sources.zip(&shot.source_hashes) {
        let mut output = OutputFile {
            extension: source.extension(),
            bytes: Cow::Borrowed(file_bytes),
            hash: source_hash,
            modified: source.modified,
        };
        let destination = file_path(&directory, stem, &output.extension);
        match metadata_for(shot, &record, &destination, file_bytes)? {
            MetadataOutput::Unchanged => {}
            MetadataOutput::Sidecar(xmp) => sidecar = Some(sidecar_output(xmp)),
            MetadataOutput::RewrittenFile(rewritten) => {
                output.hash = xxh3_64(&rewritten);
                output.bytes = Cow::Owned(rewritten);
            }
        }
        files.push(output);
    }
    record.file_size = files[0].bytes.len() as u64;
    Ok(PreparedOutputs {
        record,
        files,
        sidecar,
    })
}

fn metadata_for(
    shot: &ShotInMemory,
    record: &ImageRecord,
    destination: &Path,
    file_bytes: &[u8],
) -> Result<MetadataOutput, IngestError> {
    let Some(write_metadata) = &shot.context.settings.metadata else {
        return Ok(MetadataOutput::Unchanged);
    };
    write_metadata(FileForMetadata {
        record,
        destination,
        sequence_number: shot.pending.sequence_number,
        bytes: file_bytes,
    })
    .map_err(IngestError::Metadata)
}

fn sidecar_output(xmp: Vec<u8>) -> OutputFile<'static> {
    OutputFile {
        extension: "xmp".to_owned(),
        hash: xxh3_64(&xmp),
        bytes: Cow::Owned(xmp),
        modified: SystemTime::now(),
    }
}

fn describe_record(shot: &ShotInMemory, directory: &Path, stem: &str) -> ImageRecord {
    let primary = &shot.pending.shot.primary;
    let companion = shot.pending.shot.companion.as_ref();
    let mut record = ImageRecord {
        id: shot.pending.id,
        path: file_path(directory, stem, &primary.extension()),
        companion: companion.map(|jpeg| file_path(directory, stem, &jpeg.extension())),
        source: Some(SourceInfo {
            card: shot.card.id(),
            original_path: primary.path.clone(),
        }),
        capture_time: None,
        camera: Default::default(),
        orientation: Default::default(),
        file_size: 0,
        tagged: false,
        rating: Rating::default(),
        label: None,
    };
    if let Some(info) = &shot.facts.info {
        info.apply_to(&mut record);
    }
    record
}

fn write_claimed_name(
    shot: &ShotInMemory,
    claimed: ClaimedName,
) -> Result<ImageRecord, IngestError> {
    let hashed_keys: Vec<(FileKey, u64)> = shot
        .pending
        .keys
        .iter()
        .cloned()
        .zip(shot.source_hashes.iter().copied())
        .collect();
    let written = publish_missing_files(
        &shot.context.settings.roots,
        &claimed.folder,
        &claimed.stem,
        &claimed.outputs.files,
        claimed.outputs.sidecar.as_ref(),
        shot.context.settings.verify,
    )
    .and_then(|()| {
        shot.context
            .ledger
            .record_ingested(&hashed_keys, &claimed.key)
    });
    if written.is_err() {
        shot.context.reserved_stems.release(&claimed.key);
    }
    written.map(|()| claimed.outputs.record)
}

fn stem_for_attempt(wanted_stem: &str, attempt: u32) -> String {
    match attempt {
        0 => wanted_stem.to_owned(),
        suffix => format!("{wanted_stem}_{suffix}"),
    }
}

fn capture_time_or_modification_time(facts: &CaptureFacts, file: &SourceFile) -> NaiveDateTime {
    facts
        .info
        .as_ref()
        .and_then(|info| info.capture_time)
        .unwrap_or_else(|| DateTime::<Local>::from(file.modified).naive_local())
}
