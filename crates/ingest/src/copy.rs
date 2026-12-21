use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Local, NaiveDateTime};
use photorig_core::{FileTiming, ImageId, ImageRecord, Rating, SourceInfo};
use xxhash_rust::xxh3::xxh3_64;

use crate::capture::{CaptureFacts, read_capture_facts};
use crate::claim::{Claim, ReservedStems, claim_free_stem, retry_while_name_is_taken, stem_key};
use crate::destination::{
    OutputFile, SIDECAR_EXTENSION, WritePhases, file_path, inspect_stem, publish_missing_files,
};
use crate::ledger::{FileKey, Ledger};
use crate::listing::{FileKind, Shot, SourceFile};
use crate::naming::{Layout, NameValues};
use crate::read_back::Verification;
use crate::{Card, FileForMetadata, IngestError, MetadataOutput, MetadataWriter};

pub(crate) struct CopySettings {
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) layout: Layout,
    pub(crate) verification: Verification,
    pub(crate) metadata: Option<MetadataWriter>,
    pub(crate) preview_long_edge: u32,
    pub(crate) filters: crate::filters::IngestFilters,
    pub(crate) record_timings: bool,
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
    pub(crate) already_ingested: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CopyMeasures {
    pub(crate) timing: FileTiming,
    pub(crate) files_verified_from_cache: u32,
}

#[derive(Debug)]
pub(crate) struct CopiedShot {
    pub(crate) record: ImageRecord,
    pub(crate) skipped_metadata: Vec<SkippedMetadata>,
    pub(crate) preview_jpeg: Option<Vec<u8>>,
    pub(crate) measures: CopyMeasures,
}

#[derive(Debug)]
pub(crate) struct SkippedMetadata {
    pub(crate) file_name: String,
    pub(crate) reason: String,
}

pub(crate) struct DestinationName {
    pub(crate) folder: PathBuf,
    pub(crate) wanted_stem: String,
}

pub(crate) fn destination_name(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    facts: &CaptureFacts,
) -> DestinationName {
    name_for_file(
        &context.settings.layout,
        card.label(),
        &pending.shot.primary,
        pending.sequence_number,
        facts,
    )
}

pub(crate) fn name_for_file(
    layout: &Layout,
    card_label: &str,
    primary: &SourceFile,
    sequence_number: u32,
    facts: &CaptureFacts,
) -> DestinationName {
    let original_stem = primary.stem();
    let values = NameValues {
        captured: capture_time_or_modification_time(facts, primary),
        camera: facts
            .info
            .as_ref()
            .and_then(|info| info.camera.model.as_deref()),
        card: card_label,
        sequence_number,
        original_stem: &original_stem,
    };
    let folder = layout.relative_folder(&values);
    let wanted_stem = match primary.kind.takes_template_name() {
        true => layout.file_stem(&values, &original_stem),
        false => original_stem.clone(),
    };
    DestinationName {
        folder,
        wanted_stem,
    }
}

pub(crate) fn copy_shot(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    read: Duration,
    bytes_per_file: &[Vec<u8>],
) -> Result<CopiedShot, IngestError> {
    let shot = read_shot_facts(context, card, pending, bytes_per_file);
    let name = destination_name(context, card, pending, &shot.facts);
    let written = retry_while_name_is_taken(|| {
        let claim = claim_name_for_shot(&shot, &name)?;
        write_claimed_name(&shot, &name.folder, claim, read)
    })?;
    Ok(CopiedShot {
        record: written.record,
        skipped_metadata: written.skipped_metadata,
        preview_jpeg: shot.facts.preview_jpeg,
        measures: written.measures,
    })
}

struct ShotInMemory<'a> {
    context: &'a CopyContext,
    card: &'a Card,
    pending: &'a PendingShot,
    bytes_per_file: &'a [Vec<u8>],
    source_hashes: Vec<u64>,
    facts: CaptureFacts,
}

struct PreparedOutputs<'a> {
    record: ImageRecord,
    files: Vec<OutputFile<'a>>,
    sidecar: Option<OutputFile<'a>>,
    skipped_metadata: Vec<SkippedMetadata>,
    metadata_time: Duration,
}

fn read_shot_facts<'a>(
    context: &'a CopyContext,
    card: &'a Card,
    pending: &'a PendingShot,
    bytes_per_file: &'a [Vec<u8>],
) -> ShotInMemory<'a> {
    ShotInMemory {
        context,
        card,
        pending,
        bytes_per_file,
        source_hashes: bytes_per_file.iter().map(|bytes| xxh3_64(bytes)).collect(),
        facts: read_capture_facts(
            pending.shot.primary.kind,
            &bytes_per_file[0],
            context.settings.preview_long_edge,
        ),
    }
}

fn claim_name_for_shot<'a>(
    shot: &ShotInMemory<'a>,
    name: &DestinationName,
) -> Result<Claim<PreparedOutputs<'a>>, IngestError> {
    let roots = &shot.context.settings.roots;
    claim_free_stem(
        shot.context,
        &shot.pending.keys,
        &name.wanted_stem,
        |stem| stem_key(&roots[0], &name.folder, stem),
        |stem| {
            let outputs = prepare_outputs(shot, &name.folder, stem)?;
            let state = inspect_stem(roots, &name.folder, stem, &outputs.files)?;
            Ok((state, outputs))
        },
    )
}

#[derive(Clone, Copy)]
struct FileInMemory<'a> {
    source: &'a SourceFile,
    bytes: &'a [u8],
    hash: u64,
}

impl<'a> FileInMemory<'a> {
    fn unchanged_output(self) -> OutputFile<'a> {
        OutputFile {
            extension: self.source.extension(),
            bytes: Cow::Borrowed(self.bytes),
            hash: self.hash,
            modified: self.source.modified,
        }
    }
}

impl<'a> ShotInMemory<'a> {
    fn files(&self) -> impl Iterator<Item = FileInMemory<'a>> {
        self.pending
            .shot
            .files()
            .zip(self.bytes_per_file)
            .zip(&self.source_hashes)
            .map(|((source, bytes), &hash)| FileInMemory {
                source,
                bytes,
                hash,
            })
    }
}

fn prepare_outputs<'a>(
    shot: &ShotInMemory<'a>,
    folder: &Path,
    stem: &str,
) -> Result<PreparedOutputs<'a>, IngestError> {
    let directory = shot.context.settings.roots[0].join(folder);
    let mut record = describe_record(shot, &directory, stem);
    let is_card_sidecar = |file: &FileInMemory| file.source.kind == FileKind::CardSidecar;
    let card_sidecar = shot.files().find(is_card_sidecar);
    let mut files = Vec::new();
    let mut written_sidecar = None;
    let mut skipped_metadata = Vec::new();
    let mut metadata_time = Duration::ZERO;
    for file in shot.files().filter(|file| !is_card_sidecar(file)) {
        let mut output = file.unchanged_output();
        let destination = file_path(&directory, stem, &output.extension);
        let request = FileForMetadata {
            record: &record,
            destination: &destination,
            sequence_number: shot.pending.sequence_number,
            bytes: file.bytes,
            card_sidecar: card_sidecar.map(|sidecar| sidecar.bytes),
        };
        let metadata_started = Instant::now();
        match metadata_for(shot, file.source.kind, request)? {
            MetadataOutput::Unchanged => {}
            MetadataOutput::Sidecar(xmp) => written_sidecar = Some(sidecar_output(xmp)),
            MetadataOutput::RewrittenFile(rewritten) => {
                output.hash = xxh3_64(&rewritten);
                output.bytes = Cow::Owned(rewritten);
            }
            MetadataOutput::Skipped(reason) => skipped_metadata.push(SkippedMetadata {
                file_name: file_name_of(&destination),
                reason,
            }),
        }
        metadata_time += metadata_started.elapsed();
        files.push(output);
    }
    record.file_size = files[0].bytes.len() as u64;
    let sidecar = written_sidecar.or_else(|| card_sidecar.map(FileInMemory::unchanged_output));
    Ok(PreparedOutputs {
        record,
        files,
        sidecar,
        skipped_metadata,
        metadata_time,
    })
}

fn metadata_for(
    shot: &ShotInMemory,
    kind: FileKind,
    request: FileForMetadata,
) -> Result<MetadataOutput, IngestError> {
    let writer = shot.context.settings.metadata.as_ref();
    let Some(write_metadata) = writer.filter(|_| kind.is_photo()) else {
        return Ok(MetadataOutput::Unchanged);
    };
    write_metadata(request).map_err(IngestError::Metadata)
}

fn sidecar_output(xmp: Vec<u8>) -> OutputFile<'static> {
    OutputFile {
        extension: SIDECAR_EXTENSION.to_owned(),
        hash: xxh3_64(&xmp),
        bytes: Cow::Owned(xmp),
        modified: SystemTime::now(),
    }
}

fn describe_record(shot: &ShotInMemory, directory: &Path, stem: &str) -> ImageRecord {
    let primary = &shot.pending.shot.primary;
    let destination_of = |source: &SourceFile| file_path(directory, stem, &source.extension());
    let mut record = ImageRecord {
        id: shot.pending.id,
        path: destination_of(primary),
        companion: shot.pending.shot.companion.as_ref().map(destination_of),
        voice_memo: shot.pending.shot.voice_memo.as_ref().map(destination_of),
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
        shooting: Default::default(),
    };
    if let Some(info) = &shot.facts.info {
        info.apply_to(&mut record);
    }
    record
}

struct WrittenShot {
    record: ImageRecord,
    skipped_metadata: Vec<SkippedMetadata>,
    measures: CopyMeasures,
}

fn write_claimed_name(
    shot: &ShotInMemory,
    folder: &Path,
    claim: Claim<PreparedOutputs>,
    read: Duration,
) -> Result<WrittenShot, IngestError> {
    let hashed_keys: Vec<(FileKey, u64)> = shot
        .pending
        .keys
        .iter()
        .cloned()
        .zip(shot.source_hashes.iter().copied())
        .collect();
    let written = publish_missing_files(
        &shot.context.settings.roots,
        folder,
        &claim.stem,
        &claim.prepared.files,
        claim.prepared.sidecar.as_ref(),
        shot.context.settings.verification,
    )
    .and_then(|phases: WritePhases| {
        shot.context
            .ledger
            .record_ingested(&hashed_keys, &claim.key)
            .map(|()| phases)
    });
    if written.is_err() {
        shot.context.reserved_stems.release(&claim.key);
    }
    let phases = written?;
    let measures = CopyMeasures {
        timing: FileTiming {
            bytes: shot.pending.shot.total_bytes(),
            read,
            write: phases.write,
            durability: phases.durability,
            verify: phases.verify,
            metadata: claim.prepared.metadata_time,
        },
        files_verified_from_cache: phases.files_verified_from_cache(),
    };
    Ok(WrittenShot {
        record: claim.prepared.record,
        skipped_metadata: claim.prepared.skipped_metadata,
        measures,
    })
}

pub(crate) fn file_name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn capture_time_or_modification_time(facts: &CaptureFacts, file: &SourceFile) -> NaiveDateTime {
    facts
        .info
        .as_ref()
        .and_then(|info| info.capture_time)
        .unwrap_or_else(|| DateTime::<Local>::from(file.modified).naive_local())
}
