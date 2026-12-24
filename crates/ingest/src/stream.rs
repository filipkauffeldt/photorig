use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use photorig_core::FileTiming;
use xxhash_rust::xxh3::Xxh3Default;

use crate::capture::{CaptureFacts, read_header_facts};
use crate::claim::{StemState, claim_free_stem, retry_while_name_is_taken, stem_key};
use crate::clip_picture::{leaves_the_picture_name_free, read_clip_picture};
use crate::copy::{CopyContext, CopyMeasures, DestinationName, PendingShot, destination_name};
use crate::destination::{
    Content, OutputFile, PartFiles, WritePhases, inspect_file_name, inspect_related_files,
};
use crate::ledger::WrittenFile;
use crate::listing::FileKind;
use crate::presence::{BACKUP, DESTINATION};
use crate::{Card, IngestError};

pub(crate) enum Chunk {
    Data(Vec<u8>),
    ReadDone(Duration),
    Failed(IngestError),
}

pub(crate) type Chunks = Receiver<Chunk>;

pub(crate) struct StreamedCopy {
    pub(crate) folder: PathBuf,
    pub(crate) stem: String,
    pub(crate) claim_key: String,
    pub(crate) facts: CaptureFacts,
    pub(crate) read: Duration,
    // Whether what stands under the name may hold someone's edits of an earlier ingest.
    pub(crate) keeps_existing_sidecar: bool,
    pub(crate) clip_picture: Option<OutputFile<'static>>,
    pub(crate) measures: CopyMeasures,
}

pub(crate) fn copy_streamed_file(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    chunks: Chunks,
) -> Result<StreamedCopy, IngestError> {
    let facts = read_header_facts(pending.shot.primary.kind, &pending.shot.primary.path);
    let name = destination_name(context, card, pending, &facts);
    let roots = roots_to_write(context, pending);
    let final_file_name = format!("{}.{}", name.wanted_stem, pending.shot.primary.extension());
    let mut parts = PartFiles::create(&roots, &name.folder, &final_file_name)?;
    let streamed = write_every_chunk(&mut parts, chunks, pending)?;
    let durable = parts.make_durable(
        pending.shot.primary.modified,
        context.settings.verification,
        streamed.content,
    )?;
    let is_clip = pending.shot.primary.kind == FileKind::Video;
    let clip_picture = is_clip
        .then(|| read_clip_picture(&pending.shot.primary.path))
        .flatten();
    let published = retry_while_name_is_taken(|| {
        publish_under_a_free_name(
            context,
            pending,
            &parts,
            &name,
            streamed.content,
            clip_picture.as_ref(),
        )
    })?;
    let measures = CopyMeasures {
        timing: FileTiming {
            bytes: pending.shot.total_bytes(),
            read: streamed.read,
            write: streamed.write + published.phases.write,
            durability: durable.durability + published.phases.durability,
            verify: durable.verify,
            metadata: Duration::ZERO,
        },
        files_verified_from_cache: durable.files_verified_from_cache(),
    };
    Ok(StreamedCopy {
        folder: name.folder,
        stem: published.stem,
        claim_key: published.claim_key,
        facts,
        read: streamed.read,
        keeps_existing_sidecar: published.keeps_existing_sidecar,
        clip_picture,
        measures,
    })
}

struct PublishedFile {
    stem: String,
    claim_key: String,
    keeps_existing_sidecar: bool,
    phases: WritePhases,
}

struct StreamedFile {
    content: Content,
    read: Duration,
    write: Duration,
}

fn write_every_chunk(
    parts: &mut PartFiles,
    chunks: Chunks,
    pending: &PendingShot,
) -> Result<StreamedFile, IngestError> {
    let mut hasher = Xxh3Default::new();
    let mut length = 0;
    let mut read = Duration::ZERO;
    let mut write = Duration::ZERO;
    for chunk in chunks {
        match chunk {
            Chunk::Data(chunk) => {
                hasher.update(&chunk);
                length += chunk.len() as u64;
                write += parts.append(&chunk)?;
            }
            Chunk::ReadDone(read_time) => {
                read = read_time;
                break;
            }
            Chunk::Failed(failure) => return Err(failure),
        }
    }
    let source = &pending.shot.primary;
    if length != source.size {
        return Err(IngestError::ReadSource {
            path: source.path.clone(),
            source: io::ErrorKind::UnexpectedEof.into(),
        });
    }
    Ok(StreamedFile {
        content: Content {
            length,
            hash: hasher.digest(),
        },
        read,
        write,
    })
}

fn roots_to_write(context: &CopyContext, pending: &PendingShot) -> Vec<PathBuf> {
    let work = pending.work[0];
    let roots = context.settings.roots.iter().enumerate();
    roots
        .filter(|(position, _)| work.writes_to(*position))
        .map(|(_, root)| root.clone())
        .collect()
}

fn publish_under_a_free_name(
    context: &CopyContext,
    pending: &PendingShot,
    parts: &PartFiles,
    name: &DestinationName,
    content: Content,
    clip_picture: Option<&OutputFile>,
) -> Result<PublishedFile, IngestError> {
    let roots = roots_to_write(context, pending);
    let extension = pending.shot.primary.extension();
    // A photo holds its stem for every file of its name, a video only its own file name.
    let is_photo = pending.shot.is_photo();
    let key_for = |stem: &str| {
        let claimed_name = match is_photo {
            true => stem.to_owned(),
            false => format!("{stem}.{extension}"),
        };
        stem_key(
            &context.settings.roots[DESTINATION],
            &name.folder,
            &claimed_name,
        )
    };
    let claim = claim_free_stem(context, &pending.keys, &name.wanted_stem, key_for, |stem| {
        let mut state = inspect_file_name(&roots, &name.folder, stem, &extension, content)?;
        let is_own_place = pending.check.recorded_stem == Some(key_for(stem));
        if is_photo && !is_own_place && state == StemState::Vacant {
            let own_sidecar = pending.shot.own_sidecar_extension();
            state = inspect_related_files(&roots, &name.folder, stem, own_sidecar.as_deref())?;
        }
        let is_new_clip = pending.shot.primary.kind == FileKind::Video
            && !is_own_place
            && state == StemState::Vacant;
        if is_new_clip
            && !leaves_the_picture_name_free(
                context,
                &pending.keys,
                &roots,
                &name.folder,
                stem,
                &extension,
                clip_picture,
            )?
        {
            state = StemState::Occupied;
        }
        Ok((state, state == StemState::HoldsSameContent))
    })?;
    let published = parts
        .publish_where_missing(&roots, &name.folder, &claim.stem, &extension, content)
        .and_then(|phases| {
            let work = pending.work[0];
            let has_backup = context.settings.roots.len() > BACKUP;
            let written = WrittenFile {
                key: pending.keys[0].clone(),
                hash: content.hash,
                to_destination: work.to_destination,
                backup_size: (has_backup && work.to_backup).then_some(content.length),
            };
            context
                .ledger
                .record_written(&pending.keys, &claim.key, &[written])
                .map(|()| phases)
        });
    if published.is_err() {
        context.reserved_stems.release(&claim.key);
    }
    let is_own_place = pending.check.recorded_stem.as_ref() == Some(&claim.key);
    published.map(|phases| PublishedFile {
        keeps_existing_sidecar: is_own_place || claim.prepared,
        stem: claim.stem,
        claim_key: claim.key,
        phases,
    })
}
