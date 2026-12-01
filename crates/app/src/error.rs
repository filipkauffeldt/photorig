use std::error::Error;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub(crate) enum AppError {
    #[error("{flag} needs a value")]
    MissingFlagValue { flag: String },
    #[error("{flag} needs a number, got {value:?}")]
    InvalidFlagValue { flag: String, value: String },
    #[error("cannot list {}", path.display())]
    ListFolder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot read {}", path.display())]
    ReadFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot write {}", path.display())]
    WriteFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot start {program}")]
    StartEditor {
        program: String,
        source: std::io::Error,
    },
    #[error("no preview from {}", path.display())]
    Preview {
        path: PathBuf,
        source: cull_preview::Error,
    },
    #[error("cannot resize image: {reason}")]
    Resize { reason: String },
    #[error("cannot start a worker thread")]
    SpawnWorkerThread { source: std::io::Error },
    #[error("no images to benchmark")]
    NothingToBenchmark,
    #[error("timed out waiting for {awaited}")]
    BenchmarkTimedOut { awaited: &'static str },
    #[error("the wheel did not move the grid")]
    GridDidNotScroll,
    #[error("the GPU did not finish a frame: {reason}")]
    GpuWait { reason: String },
}

pub(crate) fn describe(error: &dyn Error) -> String {
    let mut description = error.to_string();
    let mut cause = error.source();
    while let Some(underlying) = cause {
        description = format!("{description}: {underlying}");
        cause = underlying.source();
    }
    description
}
