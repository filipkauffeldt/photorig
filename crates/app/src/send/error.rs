use std::path::PathBuf;

use photorig_core::path::display_path;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SendError {
    #[error("cannot read {}: {message}", display_path(path))]
    Unreadable { path: PathBuf, message: String },
    #[error("cannot decode {}: {message}", display_path(path))]
    Undecodable { path: PathBuf, message: String },
    #[error("cannot encode {}: {message}", display_path(path))]
    Unencodable { path: PathBuf, message: String },
    #[error("cannot write {}: {message}", display_path(path))]
    Unwritable { path: PathBuf, message: String },
    #[error("cannot convert {} to sRGB: {reason}", display_path(path))]
    Unconvertible {
        path: PathBuf,
        reason: super::source_facts::UnknownColors,
    },
    #[error("cannot watermark {}: {failure}", display_path(path))]
    Unwatermarkable {
        path: PathBuf,
        failure: super::watermark::WatermarkError,
    },
    #[error("cannot read the template {}: {message}", display_path(path))]
    TemplateUnusable { path: PathBuf, message: String },
    #[error("cannot read the metadata of {}: {message}", display_path(path))]
    MetadataUnusable { path: PathBuf, message: String },
    #[error("no free name for {file_name} in {}", display_path(folder))]
    NoFreeName { file_name: String, folder: PathBuf },
    #[error("{} cannot get under {megabytes} MB", display_path(path))]
    CannotFitSizeLimit { path: PathBuf, megabytes: f64 },
}

impl SendError {
    pub(crate) fn metadata_unusable(
        path: &std::path::Path,
        failure: impl std::fmt::Display,
    ) -> Self {
        Self::MetadataUnusable {
            path: path.to_owned(),
            message: failure.to_string(),
        }
    }

    pub(crate) fn undecodable(path: &std::path::Path, failure: impl std::fmt::Display) -> Self {
        Self::Undecodable {
            path: path.to_owned(),
            message: failure.to_string(),
        }
    }

    pub(crate) fn unreadable(path: &std::path::Path, failure: impl std::fmt::Display) -> Self {
        Self::Unreadable {
            path: path.to_owned(),
            message: failure.to_string(),
        }
    }

    pub(crate) fn unwritable(path: &std::path::Path, failure: impl std::fmt::Display) -> Self {
        Self::Unwritable {
            path: path.to_owned(),
            message: failure.to_string(),
        }
    }
}
