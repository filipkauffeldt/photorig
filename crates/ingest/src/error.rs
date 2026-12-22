use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("the work stopped unexpectedly")]
    StoppedUnexpectedly,
    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),
    #[error("cannot list mounted volumes: {0}")]
    ListVolumes(String),
    #[error("cannot list {}: {source}", path.display())]
    ListCard { path: PathBuf, source: io::Error },
    #[error("cannot check {}: {reason}", path.display())]
    CheckCopy { path: PathBuf, reason: String },
    #[error("cannot read {}: {source}", path.display())]
    ReadSource { path: PathBuf, source: io::Error },
    #[error("cannot write {}: {source}", path.display())]
    WriteDestination { path: PathBuf, source: io::Error },
    #[error("{} does not read back as it was written", .0.display())]
    VerificationFailed(PathBuf),
    #[error("{} appeared while it was being written", .0.display())]
    NameTakenMeanwhile(PathBuf),
    #[error("{} is still being deleted by another program", .0.display())]
    StillBeingDeleted(PathBuf),
    #[error("no free file name for {0}")]
    NoFreeName(String),
    #[error("destination {} is on the card at {}", destination.display(), card.display())]
    DestinationOnCard { destination: PathBuf, card: PathBuf },
    #[error("destination {} and watched folder {} overlap", destination.display(), watched.display())]
    WatchOverlaps {
        destination: PathBuf,
        watched: PathBuf,
    },
    #[error("the backup folder is the destination folder")]
    BackupIsDestination,
    #[error("ingest was cancelled")]
    Cancelled,
    #[error("this card is already being ingested")]
    CardAlreadyRunning,
    #[error("cannot tell locked photos apart on read-only {}", .0.display())]
    LocksUnreadable(PathBuf),
    #[error("metadata: {0}")]
    Metadata(String),
    #[error("ingest ledger: {0}")]
    Ledger(#[from] rusqlite::Error),
    #[error("no folder on the way to {} exists", .0.display())]
    NoExistingFolder(PathBuf),
    #[error("cannot tell the free space at {}: {source}", path.display())]
    FreeSpace { path: PathBuf, source: io::Error },
    #[error("cannot create the ledger folder {}: {source}", path.display())]
    LedgerFolder { path: PathBuf, source: io::Error },
}
