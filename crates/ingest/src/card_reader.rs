use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};

use photorig_core::ImageId;

use crate::IngestError;
use crate::card_job::{CardJob, CardOutcome};
use crate::copy::PendingShot;
use crate::listing::{FileKind, SourceFile};
use crate::session::image_id;
use crate::source::{FileChunks, read_whole_file};
use crate::stream::{Chunk, Chunks};

pub(crate) enum StagedShot<'a> {
    NothingToCopy(&'a PendingShot),
    InMemory(&'a PendingShot, Result<PhotoBytes, IngestError>),
    Streaming(&'a PendingShot, Chunks),
}

pub(crate) struct PhotoBytes {
    pub(crate) per_file: Vec<Vec<u8>>,
    pub(crate) read: Duration,
    pub(crate) unread_voice_memo: Option<Box<UnreadVoiceMemo>>,
}

pub(crate) struct UnreadVoiceMemo {
    pub(crate) id: ImageId,
    pub(crate) source: PathBuf,
    pub(crate) shot_without_it: PendingShot,
    pub(crate) failure: IngestError,
}

pub(crate) fn read_in_filename_order<'a>(
    job: &'a CardJob,
    staged_shots: SyncSender<StagedShot<'a>>,
) -> CardOutcome {
    for pending in &job.shots {
        if job.cancellation.is_requested() {
            return CardOutcome::Cancelled;
        }
        let read = match (pending.writes_anything(), pending.shot.is_read_whole()) {
            (false, _) => stage(&staged_shots, StagedShot::NothingToCopy(pending)),
            (true, true) => read_photo(pending, &staged_shots),
            (true, false) => stream_file(job, pending, &staged_shots),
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
    let read = read_photo_and_its_attachments(pending);
    if read.as_ref().is_err_and(was_card_removed) {
        return Err(CardOutcome::Removed);
    }
    stage(staged_shots, StagedShot::InMemory(pending, read))
}

fn read_photo_and_its_attachments(pending: &PendingShot) -> Result<PhotoBytes, IngestError> {
    let mut per_file = Vec::new();
    let mut unread_voice_memo = None;
    let mut read = Duration::ZERO;
    for (position, file) in pending.shot.files().enumerate() {
        let read_started = Instant::now();
        let attempt = read_whole_file(file).map_err(|source| read_failure(file, source));
        read += read_started.elapsed();
        match attempt {
            Ok(bytes) => per_file.push(bytes),
            Err(failure) if file.kind == FileKind::VoiceMemo && !was_card_removed(&failure) => {
                let left_out = leave_out_voice_memo(pending, position, &file.path, failure);
                unread_voice_memo = Some(Box::new(left_out));
            }
            Err(failure) => return Err(failure),
        }
    }
    Ok(PhotoBytes {
        per_file,
        read,
        unread_voice_memo,
    })
}

fn leave_out_voice_memo(
    pending: &PendingShot,
    position_among_files: usize,
    source: &Path,
    failure: IngestError,
) -> UnreadVoiceMemo {
    let mut shot_without_it = pending.clone();
    shot_without_it.shot.voice_memo = None;
    let memo_key = shot_without_it.keys.remove(position_among_files);
    shot_without_it.check.files.remove(position_among_files);
    shot_without_it.work.remove(position_among_files);
    UnreadVoiceMemo {
        id: image_id(&memo_key),
        source: source.to_owned(),
        shot_without_it,
        failure,
    }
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
    chunk_sender: &SyncSender<Chunk>,
) -> Result<(), CardOutcome> {
    let mut chunks = match FileChunks::open(file) {
        Ok(chunks) => chunks,
        Err(source) => return report_read_failure(read_failure(file, source), chunk_sender),
    };
    let mut read = Duration::ZERO;
    loop {
        if job.cancellation.is_requested() {
            let _ = chunk_sender.send(Chunk::Failed(IngestError::Cancelled));
            return Err(CardOutcome::Cancelled);
        }
        let read_started = Instant::now();
        let chunk = chunks.next_chunk();
        read += read_started.elapsed();
        match chunk {
            Ok(Some(chunk)) => {
                let writer_gave_up = chunk_sender.send(Chunk::Data(chunk)).is_err();
                if writer_gave_up {
                    return Ok(());
                }
            }
            Ok(None) => {
                let _ = chunk_sender.send(Chunk::ReadDone(read));
                return Ok(());
            }
            Err(source) => return report_read_failure(read_failure(file, source), chunk_sender),
        }
    }
}

fn report_read_failure(
    failure: IngestError,
    chunk_sender: &SyncSender<Chunk>,
) -> Result<(), CardOutcome> {
    let removed = was_card_removed(&failure);
    let _ = chunk_sender.send(Chunk::Failed(failure));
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
