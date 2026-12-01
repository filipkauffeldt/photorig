use std::io;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, SyncSender};

use crate::IngestError;
use crate::card_job::{CardJob, CardOutcome};
use crate::copy::PendingShot;
use crate::listing::SourceFile;
use crate::source::{FileChunks, read_whole_file};
use crate::stream::Chunks;

pub(crate) enum StagedShot<'a> {
    AlreadyIngested(&'a PendingShot),
    InMemory(&'a PendingShot, Result<Vec<Vec<u8>>, IngestError>),
    Streaming(&'a PendingShot, Chunks),
}

pub(crate) fn read_in_filename_order<'a>(
    job: &'a CardJob,
    staged_shots: SyncSender<StagedShot<'a>>,
) -> CardOutcome {
    for pending in &job.shots {
        if job.cancelled.load(Ordering::Relaxed) {
            return CardOutcome::Cancelled;
        }
        let read = match (pending.already_ingested, pending.shot.is_photo()) {
            (true, _) => stage(&staged_shots, StagedShot::AlreadyIngested(pending)),
            (false, true) => read_photo(pending, &staged_shots),
            (false, false) => stream_file(job, pending, &staged_shots),
        };
        if let Err(interruption) = read {
            return interruption;
        }
    }
    CardOutcome::Completed
}

fn stage<'a>(
    staged_shots: &SyncSender<StagedShot<'a>>,
    staged: StagedShot<'a>,
) -> Result<(), CardOutcome> {
    staged_shots
        .send(staged)
        .map_err(|_| CardOutcome::Cancelled)
}

fn read_photo<'a>(
    pending: &'a PendingShot,
    staged_shots: &SyncSender<StagedShot<'a>>,
) -> Result<(), CardOutcome> {
    let read: Result<Vec<Vec<u8>>, IngestError> = pending
        .shot
        .files()
        .map(|file| read_whole_file(file).map_err(|source| read_failure(file, source)))
        .collect();
    if read.as_ref().is_err_and(was_card_removed) {
        return Err(CardOutcome::Removed);
    }
    stage(staged_shots, StagedShot::InMemory(pending, read))
}

fn stream_file<'a>(
    job: &CardJob,
    pending: &'a PendingShot,
    staged_shots: &SyncSender<StagedShot<'a>>,
) -> Result<(), CardOutcome> {
    let (chunk_sender, chunks) = mpsc::sync_channel(1);
    stage(staged_shots, StagedShot::Streaming(pending, chunks))?;
    send_chunks(job, &pending.shot.primary, &chunk_sender)
}

fn send_chunks(
    job: &CardJob,
    file: &SourceFile,
    chunk_sender: &SyncSender<Result<Vec<u8>, IngestError>>,
) -> Result<(), CardOutcome> {
    let mut chunks = match FileChunks::open(file) {
        Ok(chunks) => chunks,
        Err(source) => return report_read_failure(read_failure(file, source), chunk_sender),
    };
    loop {
        if job.cancelled.load(Ordering::Relaxed) {
            // The writer may already have given up on this file, which is just as good.
            let _ = chunk_sender.send(Err(IngestError::Cancelled));
            return Err(CardOutcome::Cancelled);
        }
        match chunks.next_chunk() {
            Ok(Some(chunk)) => {
                let writer_gave_up = chunk_sender.send(Ok(chunk)).is_err();
                if writer_gave_up {
                    return Ok(());
                }
            }
            Ok(None) => return Ok(()),
            Err(source) => return report_read_failure(read_failure(file, source), chunk_sender),
        }
    }
}

fn report_read_failure(
    failure: IngestError,
    chunk_sender: &SyncSender<Result<Vec<u8>, IngestError>>,
) -> Result<(), CardOutcome> {
    let removed = was_card_removed(&failure);
    // The writer may already have given up on this file, which is just as good.
    let _ = chunk_sender.send(Err(failure));
    match removed {
        true => Err(CardOutcome::Removed),
        false => Ok(()),
    }
}

fn read_failure(file: &SourceFile, source: io::Error) -> IngestError {
    IngestError::ReadSource {
        path: file.path.clone(),
        source,
    }
}

fn was_card_removed(failure: &IngestError) -> bool {
    let IngestError::ReadSource { path, source } = failure else {
        return false;
    };
    let folder_is_gone = path.parent().is_some_and(|folder| !folder.is_dir());
    source.kind() != io::ErrorKind::UnexpectedEof && folder_is_gone
}
