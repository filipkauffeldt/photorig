use std::io;
use std::sync::mpsc::Receiver;

use xxhash_rust::xxh3::{Xxh3Default, xxh3_64};

use crate::capture::CaptureFacts;
use crate::claim::{claim_free_stem, stem_key};
use crate::copy::{CopyContext, DestinationName, PendingShot, destination_name};
use crate::destination::{Content, PartFiles, inspect_file_name};
use crate::{Card, IngestError};

pub(crate) type Chunks = Receiver<Result<Vec<u8>, IngestError>>;

pub(crate) fn copy_streamed_file(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    chunks: Chunks,
) -> Result<(), IngestError> {
    let name = destination_name(context, card, pending, &CaptureFacts::default());
    let roots = &context.settings.roots;
    let mut parts = PartFiles::create(roots, &name.folder, &part_name(&name, pending))?;
    let content = write_every_chunk(&mut parts, chunks, pending)?;
    parts.make_durable(
        pending.shot.primary.modified,
        context.settings.verify,
        content,
    )?;
    publish_under_a_free_name(context, pending, &parts, &name, content)
}

fn part_name(name: &DestinationName, pending: &PendingShot) -> String {
    // Unique per source file, so two cards streaming the same name never share a part, and
    // stable across runs, so an interrupted copy is overwritten rather than left behind.
    let fingerprint = xxh3_64(pending.keys[0].fingerprint().as_bytes());
    let extension = pending.shot.primary.extension();
    format!("{}.{extension}.{fingerprint:016x}.part", name.wanted_stem)
}

fn write_every_chunk(
    parts: &mut PartFiles,
    chunks: Chunks,
    pending: &PendingShot,
) -> Result<Content, IngestError> {
    let mut hasher = Xxh3Default::new();
    let mut length = 0;
    for chunk in chunks {
        let chunk = chunk?;
        hasher.update(&chunk);
        length += chunk.len() as u64;
        parts.append(&chunk)?;
    }
    let source = &pending.shot.primary;
    if length != source.size {
        return Err(IngestError::ReadSource {
            path: source.path.clone(),
            source: io::ErrorKind::UnexpectedEof.into(),
        });
    }
    Ok(Content {
        length,
        hash: hasher.digest(),
    })
}

fn publish_under_a_free_name(
    context: &CopyContext,
    pending: &PendingShot,
    parts: &PartFiles,
    name: &DestinationName,
    content: Content,
) -> Result<(), IngestError> {
    let roots = &context.settings.roots;
    let extension = pending.shot.primary.extension();
    let claim = claim_free_stem(
        context,
        &pending.keys,
        &name.wanted_stem,
        |stem| stem_key(&roots[0], &name.folder, &format!("{stem}.{extension}")),
        |stem| {
            let state = inspect_file_name(roots, &name.folder, stem, &extension, content)?;
            Ok((state, ()))
        },
    )?;
    let published = parts
        .publish_where_missing(roots, &name.folder, &claim.stem, &extension)
        .and_then(|()| {
            let hashed_keys = [(pending.keys[0].clone(), content.hash)];
            context.ledger.record_ingested(&hashed_keys, &claim.key)
        });
    if published.is_err() {
        context.reserved_stems.release(&claim.key);
    }
    published
}
