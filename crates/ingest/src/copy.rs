use std::borrow::Cow;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Local, NaiveDateTime};
use photorig_core::{FileTiming, ImageId, ImageRecord, Rating, SourceInfo};
use photorig_preview::{CameraRating, read_camera_rating};
use xxhash_rust::xxh3::xxh3_64;

use crate::capture::{CaptureFacts, read_capture_facts};
use crate::claim::{
    Claim, ReservedStems, StemState, claim_free_stem, retry_while_name_is_taken, stem_key,
};
use crate::destination::{
    OutputFile, SIDECAR_EXTENSION, Target, WritePhases, file_path, inspect_stem,
    publish_missing_files,
};
use crate::join::{
    LoneHalf, Partner, joined_record, leaves_room, lone_half, partner_as_it_stands,
    places_a_partner_stands_at, wait_for_turn,
};
use crate::ledger::{FileKey, Ledger, NameUse, PlacedShot, ShotPlace, WrittenFile};
use crate::listing::{FileKind, Shot, SourceFile};
use crate::naming::{Layout, NameCodes, NameValues, NamedFile};
use crate::presence::{BACKUP, DESTINATION, FileWork, ShotCheck};
use crate::read_back::Verification;
use crate::source::read_whole_file;
use crate::stream::StreamedCopy;
use crate::{Card, FileForMetadata, IngestError, MetadataOutput, MetadataWriter};

pub(crate) struct CopySettings {
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) layout: Layout,
    pub(crate) name_codes: Option<Box<NameCodes<'static>>>,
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
    pub(crate) check: ShotCheck,
    pub(crate) work: Vec<FileWork>,
}

impl PendingShot {
    pub(crate) fn writes_anything(&self) -> bool {
        self.work.iter().any(|work| work.writes())
    }

    pub(crate) fn has_missing_files(&self) -> bool {
        self.work.iter().any(|work| work.is_missing)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CopyMeasures {
    pub(crate) timing: FileTiming,
    pub(crate) files_verified_from_cache: u32,
}

#[derive(Debug)]
pub(crate) struct CopiedShot {
    pub(crate) record: Option<ImageRecord>,
    // The other half of the picture, which was in the destination already.
    pub(crate) partner: Option<Partner>,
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
    // A file coming back takes the place the backup has it, so the two stay alike.
    let files = &pending.check.files;
    let kept = files
        .iter()
        .find_map(|file| file.path_in_destination.as_deref());
    let backed_up = files.iter().find_map(|file| file.path_in_backup.as_deref());
    match kept.or(backed_up) {
        Some(existing) => name_of_copy(existing),
        None => name_for_file(
            &context.settings.layout,
            context.settings.name_codes.as_deref(),
            card.label(),
            &pending.shot.primary,
            pending.sequence_number,
            facts,
        ),
    }
}

fn name_of_copy(relative_path: &Path) -> DestinationName {
    DestinationName {
        folder: relative_path
            .parent()
            .map(Path::to_owned)
            .unwrap_or_default(),
        wanted_stem: relative_path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    }
}

pub(crate) fn name_for_file(
    layout: &Layout,
    codes: Option<&NameCodes>,
    card_label: &str,
    primary: &SourceFile,
    sequence_number: u32,
    facts: &CaptureFacts,
) -> DestinationName {
    let original_stem = primary.stem();
    let info = facts.info.as_ref();
    let file = NamedFile {
        path_on_card: &primary.path,
        captured: capture_time_or_modification_time(facts, primary),
        camera: info.map(|info| &info.camera),
        shooting: info.map(|info| &info.shooting),
        sequence_number,
    };
    let values = NameValues {
        captured: file.captured,
        camera: info.and_then(|info| info.camera.model.as_deref()),
        card: card_label,
        sequence_number,
        original_stem: &original_stem,
        hot_code: &|name| codes.and_then(|codes| codes(name, &file)),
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
    let lone = lone_half(&pending.shot, shot.facts.info.as_ref());
    let destination = &context.settings.roots[DESTINATION];
    let _turn = lone.as_ref().map(|lone| wait_for_turn(destination, lone));
    let written = retry_while_name_is_taken(|| {
        if let Some(lone) = &lone
            && let Some(written) = write_beside_the_partner(&shot, lone, read)?
        {
            return Ok(written);
        }
        let claim = claim_name_for_shot(&shot, &name)?;
        let placed = lone
            .as_ref()
            .and_then(|lone| placed_shot(&shot, lone, &name.folder, &claim.stem));
        let name_use = NameUse::TakesItOver(placed.as_ref());
        write_claimed_name(&shot, &name.folder, claim, read, name_use)
    })?;
    Ok(CopiedShot {
        record: written.record,
        partner: written.partner,
        skipped_metadata: written.skipped_metadata,
        preview_jpeg: shot.facts.preview_jpeg,
        measures: written.measures,
    })
}

// The picture itself is in place already. Its memo, its sidecar and its metadata follow it.
pub(crate) fn copy_files_beside_a_streamed_picture(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    picture: StreamedCopy,
) -> Result<CopiedShot, IngestError> {
    let bytes_per_file = read_all_but_the_picture(pending)?;
    let mut shot = read_shot_facts(context, card, pending, &bytes_per_file);
    shot.facts = picture.facts;
    let mut prepared = prepare_outputs(&shot, &picture.folder, &picture.stem)?;
    let the_picture = 0;
    (prepared.outputs)
        .retain(|planned| planned.goes_with != the_picture || planned.output.is_generated);
    prepared.record.file_size = pending.shot.primary.size;
    if picture.keeps_existing_sidecar {
        keep_existing_generated_sidecars(&mut prepared.outputs);
    }
    let claim = Claim {
        stem: picture.stem,
        key: picture.claim_key,
        prepared,
    };
    let written = write_claimed_name(
        &shot,
        &picture.folder,
        claim,
        picture.read,
        NameUse::TakesItOver(None),
    )?;
    let mut measures = picture.measures;
    measures.timing.metadata = written.measures.timing.metadata;
    Ok(CopiedShot {
        record: written.record,
        partner: None,
        skipped_metadata: written.skipped_metadata,
        preview_jpeg: None,
        measures,
    })
}

// An empty entry stands for the picture, which is never in memory as a whole.
fn read_all_but_the_picture(pending: &PendingShot) -> Result<Vec<Vec<u8>>, IngestError> {
    let attached = pending.shot.files().skip(1).map(|file| {
        read_whole_file(file).map_err(|source| IngestError::ReadSource {
            path: file.path.clone(),
            source,
        })
    });
    std::iter::once(Ok(Vec::new())).chain(attached).collect()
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
    outputs: Vec<PlannedOutput<'a>>,
    skipped_metadata: Vec<(usize, SkippedMetadata)>,
    metadata_time: Duration,
}

struct PlannedOutput<'a> {
    // The card file whose work decides which folders this is written to.
    goes_with: usize,
    output: OutputFile<'a>,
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

// `None` where no other half of the picture is waiting for this one.
fn write_beside_the_partner(
    shot: &ShotInMemory,
    lone: &LoneHalf,
    read: Duration,
) -> Result<Option<WrittenShot>, IngestError> {
    let context = shot.context;
    for partner in places_a_partner_stands_at(context, shot.pending, lone)? {
        let ShotPlace { folder, stem } = &partner.place;
        let mut prepared = prepare_outputs(shot, folder, stem)?;
        let targets = targets_of(shot, &prepared.outputs);
        if !leaves_room(context, shot.pending, lone, &partner, &targets)? {
            continue;
        }
        drop(targets);
        let partner_found = partner_as_it_stands(context, &partner)?;
        // The partner's sidecar describes the picture already.
        keep_existing_generated_sidecars(&mut prepared.outputs);
        context
            .reserved_stems
            .join(&partner.stem_key, &shot.pending.keys);
        let claim = Claim {
            stem: stem.clone(),
            key: partner.stem_key.clone(),
            prepared,
        };
        let written = write_claimed_name(shot, folder, claim, read, NameUse::JoinsAPartner)?;
        return Ok(Some(WrittenShot {
            record: written
                .record
                .map(|record| joined_record(record, lone, &partner)),
            partner: Some(partner_found),
            ..written
        }));
    }
    Ok(None)
}

fn placed_shot(
    shot: &ShotInMemory,
    lone: &LoneHalf,
    folder: &Path,
    stem: &str,
) -> Option<PlacedShot> {
    let reaches_destination = shot.pending.work.iter().all(|work| work.to_destination);
    reaches_destination.then(|| PlacedShot {
        card_stem: lone.identity.card_stem.clone(),
        captured: lone.identity.captured,
        place: ShotPlace {
            folder: folder.to_owned(),
            stem: stem.to_owned(),
        },
    })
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
        |stem| stem_key(&roots[DESTINATION], &name.folder, stem),
        |stem| {
            let mut prepared = prepare_outputs(shot, &name.folder, stem)?;
            // Where the shot was written before, the other files under its name are its own.
            let claim_key = stem_key(&roots[DESTINATION], &name.folder, stem);
            let is_own_place = shot.pending.check.recorded_stem == Some(claim_key);
            let targets = targets_of(shot, &prepared.outputs);
            let own_sidecar = shot.pending.shot.own_sidecar_extension();
            let state = inspect_stem(
                &targets,
                &name.folder,
                stem,
                is_own_place,
                own_sidecar.as_deref(),
            )?;
            if is_own_place || state == StemState::HoldsSameContent {
                keep_existing_generated_sidecars(&mut prepared.outputs);
            }
            Ok((state, prepared))
        },
    )
}

fn targets_of<'a, 'b>(
    shot: &ShotInMemory<'a>,
    outputs: &'a [PlannedOutput<'b>],
) -> Vec<Target<'a, 'b>> {
    let roots = shot.context.settings.roots.iter().enumerate();
    roots
        .map(|(position, root)| Target {
            root,
            outputs: outputs
                .iter()
                .filter(|planned| shot.pending.work[planned.goes_with].writes_to(position))
                .map(|planned| &planned.output)
                .collect(),
        })
        .filter(|target| !target.outputs.is_empty())
        .collect()
}

fn keep_existing_generated_sidecars(outputs: &mut [PlannedOutput]) {
    for planned in outputs
        .iter_mut()
        .filter(|planned| planned.output.is_generated)
    {
        planned.output.yields_to_existing = true;
    }
}

#[derive(Clone, Copy)]
struct FileInMemory<'a> {
    position: usize,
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
            is_generated: false,
            yields_to_existing: false,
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
            .enumerate()
            .map(|(position, ((source, bytes), &hash))| FileInMemory {
                position,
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
    let directory = shot.context.settings.roots[DESTINATION].join(folder);
    let mut record = describe_record(shot, &directory, stem);
    let is_card_sidecar = |file: &FileInMemory| file.source.kind == FileKind::CardSidecar;
    let card_sidecar = shot.files().find(is_card_sidecar);
    let mut outputs = Vec::new();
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
        match metadata_for(shot, file.source, request)? {
            MetadataOutput::Unchanged => {}
            MetadataOutput::Sidecar(xmp) => {
                written_sidecar = Some((file.position, sidecar_output(xmp)));
            }
            MetadataOutput::RewrittenFile(rewritten) => replace_contents(&mut output, rewritten),
            MetadataOutput::RewrittenFileAndCardSidecar {
                file: rewritten,
                card_sidecar,
            } => {
                replace_contents(&mut output, rewritten);
                written_sidecar = Some((file.position, sidecar_output(card_sidecar)));
            }
            MetadataOutput::Skipped(reason) => {
                let skipped = SkippedMetadata {
                    file_name: file_name_of(&destination),
                    reason,
                };
                skipped_metadata.push((file.position, skipped));
            }
        }
        metadata_time += metadata_started.elapsed();
        outputs.push(PlannedOutput {
            goes_with: file.position,
            output,
        });
    }
    record.file_size = outputs[0].output.bytes.len() as u64;
    let mut sidecar = sidecar_to_write(card_sidecar, written_sidecar);
    if let Some(planned) = &mut sidecar {
        planned.output.extension = (shot.pending.shot).sidecar_extension(&planned.output.extension);
    }
    outputs.extend(sidecar);
    Ok(PreparedOutputs {
        record,
        outputs,
        skipped_metadata,
        metadata_time,
    })
}

fn replace_contents(output: &mut OutputFile, rewritten: Vec<u8>) {
    output.hash = xxh3_64(&rewritten);
    output.bytes = Cow::Owned(rewritten);
}

fn sidecar_to_write<'a>(
    card_sidecar: Option<FileInMemory<'a>>,
    written: Option<(usize, OutputFile<'static>)>,
) -> Option<PlannedOutput<'a>> {
    match (card_sidecar, written) {
        (Some(on_card), written) => Some(PlannedOutput {
            goes_with: on_card.position,
            output: written.map_or_else(
                || on_card.unchanged_output(),
                |(_, output)| OutputFile {
                    is_generated: false,
                    ..output
                },
            ),
        }),
        (None, Some((goes_with, output))) => Some(PlannedOutput { goes_with, output }),
        (None, None) => None,
    }
}

fn metadata_for(
    shot: &ShotInMemory,
    source: &SourceFile,
    request: FileForMetadata,
) -> Result<MetadataOutput, IngestError> {
    let writer = shot.context.settings.metadata.as_ref();
    let takes_metadata = source.kind.is_photo() && !shot.pending.shot.describes_through_raw(source);
    let Some(write_metadata) = writer.filter(|_| takes_metadata) else {
        return Ok(MetadataOutput::Unchanged);
    };
    write_metadata(request).map_err(IngestError::Metadata)
}

pub(crate) fn sidecar_output(xmp: Vec<u8>) -> OutputFile<'static> {
    OutputFile {
        extension: SIDECAR_EXTENSION.to_owned(),
        hash: xxh3_64(&xmp),
        bytes: Cow::Owned(xmp),
        modified: SystemTime::now(),
        is_generated: true,
        yields_to_existing: false,
    }
}

pub(crate) fn record_without_facts(
    card: &Card,
    pending: &PendingShot,
    directory: &Path,
    stem: &str,
) -> ImageRecord {
    let primary = &pending.shot.primary;
    let path_of = |source: &SourceFile| file_path(directory, stem, &source.extension());
    ImageRecord {
        id: pending.id,
        path: path_of(primary),
        companion: pending.shot.companion.as_ref().map(path_of),
        voice_memo: pending.shot.voice_memo.as_ref().map(path_of),
        source: Some(SourceInfo {
            card: card.id(),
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
    }
}

fn describe_record(shot: &ShotInMemory, directory: &Path, stem: &str) -> ImageRecord {
    let primary = &shot.pending.shot.primary;
    let mut record = record_without_facts(shot.card, shot.pending, directory, stem);
    if let Some(info) = &shot.facts.info {
        info.apply_to(&mut record);
    }
    // A JPEG's facts come from its Exif block alone, which leaves out its XMP.
    if primary.kind == FileKind::Jpeg
        && let Ok(CameraRating::Marked(rating)) =
            read_camera_rating(&mut Cursor::new(&shot.bytes_per_file[0]))
    {
        record.rating = rating;
    }
    record
}

// Files left where they were keep their own names; `None` when the photo itself is not there.
fn record_as_in_destination(shot: &ShotInMemory, written: ImageRecord) -> Option<ImageRecord> {
    let work = &shot.pending.work;
    if !work.iter().any(|work| work.to_destination) {
        return None;
    }
    let root = &shot.context.settings.roots[DESTINATION];
    let mut places = shot
        .pending
        .shot
        .files()
        .zip(work.iter().zip(&shot.pending.check.files))
        .map(|(source, (work, checked))| {
            let path = match work.to_destination {
                true => Some(written.path.with_extension(source.extension())),
                false => checked
                    .path_in_destination
                    .as_ref()
                    .map(|kept| root.join(kept)),
            };
            (source.kind, path)
        });
    let (_, primary) = places.next()?;
    let others: Vec<(FileKind, Option<PathBuf>)> = places.collect();
    let place_of = |wanted: FileKind| {
        others
            .iter()
            .find(|(kind, _)| *kind == wanted)
            .and_then(|(_, path)| path.clone())
    };
    Some(ImageRecord {
        path: primary?,
        companion: written
            .companion
            .and_then(|_| place_of(FileKind::Jpeg).or_else(|| place_of(FileKind::Heif))),
        voice_memo: written
            .voice_memo
            .and_then(|_| place_of(FileKind::VoiceMemo)),
        ..written
    })
}

struct WrittenShot {
    record: Option<ImageRecord>,
    partner: Option<Partner>,
    skipped_metadata: Vec<SkippedMetadata>,
    measures: CopyMeasures,
}

fn write_claimed_name(
    shot: &ShotInMemory,
    folder: &Path,
    claim: Claim<PreparedOutputs>,
    read: Duration,
    name_use: NameUse,
) -> Result<WrittenShot, IngestError> {
    let targets = targets_of(shot, &claim.prepared.outputs);
    let written = publish_missing_files(
        &targets,
        folder,
        &claim.stem,
        shot.context.settings.verification,
    )
    .and_then(|phases: WritePhases| {
        record_written_files(shot, &claim.key, &claim.prepared.outputs, name_use).map(|()| phases)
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
    let skipped_metadata = claim
        .prepared
        .skipped_metadata
        .into_iter()
        .filter(|(position, _)| shot.pending.work[*position].writes())
        .map(|(_, skipped)| skipped)
        .collect();
    Ok(WrittenShot {
        record: record_as_in_destination(shot, claim.prepared.record),
        partner: None,
        skipped_metadata,
        measures,
    })
}

fn record_written_files(
    shot: &ShotInMemory,
    claim_key: &str,
    outputs: &[PlannedOutput],
    name_use: NameUse,
) -> Result<(), IngestError> {
    let has_backup = shot.context.settings.roots.len() > BACKUP;
    let card_files = outputs
        .iter()
        .filter(|planned| !planned.output.is_generated);
    let written: Vec<WrittenFile> = card_files
        .filter(|planned| shot.pending.work[planned.goes_with].writes())
        .map(|planned| {
            let work = shot.pending.work[planned.goes_with];
            let size = planned.output.bytes.len() as u64;
            WrittenFile {
                key: shot.pending.keys[planned.goes_with].clone(),
                hash: shot.source_hashes[planned.goes_with],
                to_destination: work.to_destination,
                backup_size: (has_backup && work.to_backup).then_some(size),
            }
        })
        .collect();
    shot.context
        .ledger
        .record_under(name_use, &shot.pending.keys, claim_key, &written)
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
