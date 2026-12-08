use std::io;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use photorig_core::FileTiming;
use xxhash_rust::xxh3::{Xxh3Default, xxh3_64};

use crate::capture::CaptureFacts;
use crate::claim::{claim_free_stem, stem_key};
use crate::copy::{CopyContext, DestinationName, PendingShot, destination_name};
use crate::destination::{Content, PartFiles, WritePhases, inspect_file_name};
use crate::{Card, IngestError};

pub(crate) enum Chunk {
    Data(Vec<u8>),
    ReadDone(Duration),
    Failed(IngestError),
}

pub(crate) type Chunks = Receiver<Chunk>;

pub(crate) fn copy_streamed_file(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    chunks: Chunks,
) -> Result<FileTiming, IngestError> {
    let name = destination_name(context, card, pending, &CaptureFacts::default());
    let roots = &context.settings.roots;
    let mut parts = PartFiles::create(
        roots,
        &name.folder,
        &part_name_unique_to_source(&name, pending),
    )?;
    let streamed = write_every_chunk(&mut parts, chunks, pending)?;
    let durable = parts.make_durable(
        pending.shot.primary.modified,
        context.settings.verify,
        streamed.content,
    )?;
    let published = publish_under_a_free_name(context, pending, &parts, &name, streamed.content)?;
    Ok(FileTiming {
        bytes: pending.shot.total_bytes(),
        read: streamed.read,
        write: streamed.write + published.write,
        durability: durable.durability + published.durability,
        verify: durable.verify,
        metadata: Duration::ZERO,
    })
}

fn part_name_unique_to_source(name: &DestinationName, pending: &PendingShot) -> String {
    let fingerprint = xxh3_64(pending.keys[0].fingerprint().as_bytes());
    let extension = pending.shot.primary.extension();
    format!("{}.{extension}.{fingerprint:016x}.part", name.wanted_stem)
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

fn publish_under_a_free_name(
    context: &CopyContext,
    pending: &PendingShot,
    parts: &PartFiles,
    name: &DestinationName,
    content: Content,
) -> Result<WritePhases, IngestError> {
    let roots = &context.settings.roots;
    let extension = pending.shot.primary.extension();
    let claim = claim_free_stem(
        context,
        &pending.keys,
        &name.wanted_stem,
        |stem| stem_key(&roots[0], &name.folder, &format!("{stem}.{extension}")),
        |stem| {
            let state = inspect_file_name(roots, &name.folder, stem, &extension, content)?;
            Ok((state, WritePhases::default()))
        },
    )?;
    let published = parts
        .publish_where_missing(roots, &name.folder, &claim.stem, &extension)
        .and_then(|phases| {
            let hashed_keys = [(pending.keys[0].clone(), content.hash)];
            context
                .ledger
                .record_ingested(&hashed_keys, &claim.key)
                .map(|()| phases)
        });
    if published.is_err() {
        context.reserved_stems.release(&claim.key);
    }
    published
}
