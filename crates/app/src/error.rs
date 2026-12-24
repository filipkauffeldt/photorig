use std::error::Error;
use std::path::PathBuf;

use photorig_core::is_picture_path;
use photorig_preview::Error as PreviewError;

#[derive(Debug, thiserror::Error)]
pub(crate) enum AppError {
    #[error(
        "{} belongs to the released PhotoRig, which {app_name} never opens",
        photorig_core::path::display_path(path)
    )]
    ReleaseData {
        path: PathBuf,
        app_name: &'static str,
    },
    #[error("{flag} needs a value")]
    MissingFlagValue { flag: String },
    #[error("{flag} needs a number, got {value:?}")]
    InvalidFlagValue { flag: String, value: String },
    #[error("cannot list {}", photorig_core::path::display_path(path))]
    ListFolder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot read {}", photorig_core::path::display_path(path))]
    ReadFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot write {}", photorig_core::path::display_path(path))]
    WriteFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot encode the settings")]
    EncodeSettings { source: toml::ser::Error },
    #[error("no preview from {}", photorig_core::path::display_path(path))]
    Preview {
        path: PathBuf,
        source: photorig_preview::Error,
    },
    #[error("cannot resize image: {reason}")]
    Resize { reason: String },
    #[error("cannot start a worker thread")]
    SpawnWorkerThread { source: std::io::Error },
    #[error("the folder counting thread stopped")]
    FolderCountingStopped,
    #[error("no images to benchmark")]
    NothingToBenchmark,
    #[error("timed out waiting for {awaited}")]
    BenchmarkTimedOut { awaited: &'static str },
    #[error("no memory scenario called {name}; the scenarios are header, {known}")]
    UnknownMemoryScenario { name: String, known: String },
    #[error("the ingest scenario needs --card and --ingest-to")]
    NoIngestToMeasure,
    #[error("the folder-switch scenario needs --second-folder")]
    NoSecondFolderToMeasure,
    #[error("the wheel did not move the grid")]
    GridDidNotScroll,
    #[error("the GPU did not finish a frame: {reason}")]
    GpuWait { reason: String },
}

pub(crate) fn describe(error: &dyn Error) -> String {
    let mut description = error.to_string();
    let mut cause = error.source();
    while let Some(underlying) = cause {
        let stated = underlying.to_string();
        if !description.ends_with(&stated) {
            description = format!("{description}: {stated}");
        }
        cause = underlying.source();
    }
    description
}

// A picture PhotoRig can't open, which is neither damage nor a failure to report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CannotShow {
    HevcPicture,
    Picture(String),
}

impl AppError {
    pub(crate) fn cannot_show(&self) -> Option<CannotShow> {
        let AppError::Preview { path, source } = self else {
            return None;
        };
        match source {
            PreviewError::HevcPicture => Some(CannotShow::HevcPicture),
            PreviewError::Unsupported(_)
            | PreviewError::UnknownPicture
            | PreviewError::NoMergedPicture => Some(CannotShow::Picture(source.to_string())),
            // A JPEG this large is not shown either, and is reported as before.
            PreviewError::ImageTooLarge { .. } | PreviewError::PictureInOnePiece { .. }
                if is_picture_path(path) =>
            {
                Some(CannotShow::Picture(source.to_string()))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("cannot read a.jpg: {source}")]
    struct SpellsOutItsCause {
        source: std::io::Error,
    }

    #[test]
    fn a_cause_the_message_already_spells_out_is_not_repeated() {
        let error = SpellsOutItsCause {
            source: std::io::Error::other("permission denied"),
        };

        assert_eq!(describe(&error), "cannot read a.jpg: permission denied");
    }

    #[test]
    fn a_cause_the_message_leaves_out_follows_it() {
        let error = AppError::SpawnWorkerThread {
            source: std::io::Error::other("out of threads"),
        };

        assert_eq!(
            describe(&error),
            "cannot start a worker thread: out of threads"
        );
    }
}
