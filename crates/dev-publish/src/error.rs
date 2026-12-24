use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub(crate) enum PublishError {
    #[error("{}", crate::USAGE)]
    Usage,
    #[error("{program} failed: {reason}")]
    Command {
        program: &'static str,
        reason: String,
    },
    #[error("{}: {source}", path.display())]
    File {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("GitHub sent something unreadable: {0}")]
    UnreadableReply(#[from] serde_json::Error),
    #[error("{name} is larger than {limit} bytes")]
    TooLarge { name: String, limit: u64 },
    #[error("{} is not one of the installers", .0.display())]
    UnknownInstaller(PathBuf),
    #[error("there are no installers")]
    NoInstallers,
    #[error("{program} could not read it: {status}")]
    Unreadable {
        program: &'static str,
        status: std::process::ExitStatus,
    },
    #[error("the artifacts do not hold one installer of each kind")]
    NotOneOfEach,
    #[error("it says it was built in the future")]
    BuiltInTheFuture,
    #[error("{} is not a build of {expected} with this updater", path.display())]
    WrongBuild { path: PathBuf, expected: String },
    #[error("GITHUB_REPOSITORY is not set")]
    NoRepository,
    #[error("GITHUB_RUN_NUMBER and GITHUB_RUN_ATTEMPT are not set")]
    NoRunNumber,
    #[error("the published list could not be read: {0}")]
    PublishedList(photorig_update::UpdateError),
}

impl PublishError {
    /// Whether this is the fault of one head's files, so that the others can still be listed.
    pub(crate) fn is_of_one_build(&self) -> bool {
        matches!(
            self,
            Self::WrongBuild { .. }
                | Self::UnknownInstaller(_)
                | Self::TooLarge { .. }
                | Self::NoInstallers
                | Self::Unreadable { .. }
                | Self::NotOneOfEach
                | Self::BuiltInTheFuture
        )
    }

    pub(crate) fn file(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_owned();
        move |source| Self::File { path, source }
    }
}
