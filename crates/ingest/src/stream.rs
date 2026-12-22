use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use photorig_core::FileTiming;
use xxhash_rust::xxh3::Xxh3Default;

use crate::capture::CaptureFacts;
use crate::claim::{StemState, claim_free_stem, retry_while_name_is_taken, stem_key};
use crate::copy::{CopyContext, CopyMeasures, DestinationName, PendingShot, destination_name};
use crate::destination::{Content, PartFiles, WritePhases, inspect_file_name};
use crate::ledger::WrittenFile;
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
    // Whether what stands under the name may hold someone's edits of an earlier ingest.
    pub(crate) keeps_existing_sidecar: bool,
    pub(crate) measures: CopyMeasures,
}

pub(crate) fn copy_streamed_file(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    chunks: Chunks,
) -> Result<StreamedCopy, IngestError> {
    let name = destination_name(context, card, pending, &CaptureFacts::default());
    let roots = roots_to_write(context, pending);
    let final_file_name = format!("{}.{}", name.wanted_stem, pending.shot.primary.extension());
    let mut parts = PartFiles::create(&roots, &name.folder, &final_file_name)?;
    let streamed = write_every_chunk(&mut parts, chunks, pending)?;
    let durable = parts.make_durable(
        pending.shot.primary.modified,
        context.settings.verification,
        streamed.content,
    )?;
    let published = retry_while_name_is_taken(|| {
        publish_under_a_free_name(context, pending, &parts, &name, streamed.content)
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
        keeps_existing_sidecar: published.keeps_existing_sidecar,
        measures,
    })
}

struct PublishedFile {
    stem: String,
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
) -> Result<PublishedFile, IngestError> {
    let roots = roots_to_write(context, pending);
    let extension = pending.shot.primary.extension();
    let key_for = |stem: &str| {
        let file_name = format!("{stem}.{extension}");
        stem_key(
            &context.settings.roots[DESTINATION],
            &name.folder,
            &file_name,
        )
    };
    let claim = claim_free_stem(context, &pending.keys, &name.wanted_stem, key_for, |stem| {
        let state = inspect_file_name(&roots, &name.folder, stem, &extension, content)?;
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
        phases,
    })
}
