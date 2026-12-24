use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("development builds don't check for updates")]
    DevelopmentBuild,
    #[error("{text} is not a version")]
    InvalidVersion { text: String },
    #[error("there is no PhotoRig build for this computer")]
    UnsupportedComputer,
    #[error("can't find this program's own file: {0}")]
    ExecutableUnknown(std::io::Error),
    #[error("can't reach the update server: {message}")]
    Unreachable { message: String },
    #[error("the update server took too long to answer")]
    TimedOut,
    #[error("the update server answered {status}")]
    UnexpectedStatus { status: u16 },
    #[error("the release information is unreadable: {message}")]
    MalformedManifest { message: String },
    #[error("PhotoRig {version} has no download for this computer")]
    NoPackageForThisComputer { version: String },
    #[error("there is no disk image to fall back to")]
    NoDiskImage,
    #[error("the update key is unreadable")]
    MalformedPublicKey,
    #[error("the download's signature is unreadable")]
    MalformedSignature,
    #[error("the download's signature doesn't match, so it was discarded")]
    SignatureMismatch,
    #[error("can't save the download: {0}")]
    DownloadNotSaved(std::io::Error),
    #[error("PHOTORIG_TEST_UPDATES must be <feed url>,<version>[,<public key>]")]
    MalformedTestUpdates,
    #[error("can't write to {}", folder.display())]
    InstallFolderNotWritable { folder: PathBuf },
    #[error("installing failed: {message}")]
    InstallFailed { message: String },
    #[error("{program} is needed to install the update")]
    InstallerMissing { program: &'static str },
    #[error("installing the update was not authorised")]
    AuthorisationRefused,
    #[error("{program} failed with exit code {code}")]
    PackageManagerFailed { program: String, code: i32 },
    #[error("there is no Downloads folder to save the disk image in")]
    DownloadsFolderUnknown,
    #[error("can't open {}", path.display())]
    DiskImageNotOpened { path: PathBuf },
    #[error("no Dev builds found, try again")]
    NoDevBuilds,
    #[error("the list's signature doesn't match")]
    ListSignatureMismatch,
    #[error("install PhotoRig Dev again by hand")]
    UnreadableDevList,
    #[error("the list is older than this build")]
    ListOlderThanBuild,
    #[error("that build is gone, check again")]
    DevBuildGone,
    #[error("can't start the new version: {0}")]
    RelaunchFailed(std::io::Error),
}
