use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photorig_core::Channel;
use photorig_update::{
    AvailableUpdate, DownloadProgress, DownloadedUpdate, InstallOutcome, Relaunch, UpdateCheck,
    UpdateError, UpdateFeed,
};

use crate::build_info::VERSION;
use crate::release_notes::readable_release_notes;

pub(crate) trait UpdateSource: Send + Sync {
    fn check(&self) -> Result<Option<UpdateOffer>, UpdateProblem>;
    fn download(&self, progress: &Sender<DownloadProgress>) -> Result<(), UpdateProblem>;
    fn install(&self) -> Result<Installed, UpdateProblem>;
    fn start_new_version(&self, relaunch: &Relaunch) -> Result<(), UpdateProblem>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateOffer {
    pub(crate) version: String,
    pub(crate) notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Installed {
    ReadyToStart(Relaunch),
    DiskImageOpened { path: PathBuf },
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum UpdateProblem {
    #[error(transparent)]
    Update(#[from] UpdateError),
    #[error("no update is on offer")]
    NothingOffered,
    #[error("the update has not been downloaded")]
    NothingDownloaded,
}

#[derive(Clone)]
pub(crate) struct SuppliedUpdateSource(pub(crate) Arc<dyn UpdateSource>);

impl std::fmt::Debug for SuppliedUpdateSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SuppliedUpdateSource")
    }
}

impl PartialEq for SuppliedUpdateSource {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub(crate) fn update_source_for_this_run(
    channel: Channel,
    supplied: Option<&SuppliedUpdateSource>,
    is_headless_or_bench_run: bool,
) -> Option<Arc<dyn UpdateSource>> {
    if channel != Channel::Release {
        return None;
    }
    if let Some(supplied) = supplied {
        return Some(supplied.0.clone());
    }
    if is_headless_or_bench_run {
        return None;
    }
    let releases = ReleaseUpdates::for_this_build()?;
    Some(Arc::new(releases))
}

struct ReleaseUpdates {
    feed: UpdateFeed,
    running_version: String,
    offered: Mutex<Option<AvailableUpdate>>,
    downloaded: Mutex<Option<DownloadedUpdate>>,
}

impl ReleaseUpdates {
    fn for_this_build() -> Option<Self> {
        match photorig_update::test_updates_from_environment() {
            Ok(Some(test_updates)) => Self::from_test_feed(&test_updates),
            Ok(None) if is_a_release_build() => Some(Self::new(UpdateFeed::releases(), VERSION)),
            Ok(None) => None,
            Err(error) => {
                eprintln!("updates: {error}");
                None
            }
        }
    }

    fn from_test_feed(test_updates: &photorig_update::TestUpdates) -> Option<Self> {
        match test_updates.feed() {
            Ok(feed) => Some(Self::new(feed, &test_updates.pretend_version)),
            Err(error) => {
                eprintln!("updates: {error}");
                None
            }
        }
    }

    fn new(feed: UpdateFeed, running_version: &str) -> Self {
        Self {
            feed,
            running_version: running_version.to_owned(),
            offered: Mutex::new(None),
            downloaded: Mutex::new(None),
        }
    }

    fn offered_update(&self) -> Result<AvailableUpdate, UpdateProblem> {
        locked(&self.offered)
            .clone()
            .ok_or(UpdateProblem::NothingOffered)
    }
}

impl UpdateSource for ReleaseUpdates {
    fn check(&self) -> Result<Option<UpdateOffer>, UpdateProblem> {
        let install_kind = photorig_update::install_kind_for_this_computer()?;
        let check =
            photorig_update::check_for_update(&self.feed, &self.running_version, &install_kind)?;
        let offered = match check {
            UpdateCheck::UpToDate => None,
            UpdateCheck::Available(update) => Some(*update),
        };
        let offer = offered.as_ref().map(offer_of);
        *locked(&self.offered) = offered;
        *locked(&self.downloaded) = None;
        Ok(offer)
    }

    fn download(&self, progress: &Sender<DownloadProgress>) -> Result<(), UpdateProblem> {
        let update = self.offered_update()?;
        let downloaded = photorig_update::download_update(&self.feed, &update, progress)?;
        *locked(&self.downloaded) = Some(downloaded);
        Ok(())
    }

    fn install(&self) -> Result<Installed, UpdateProblem> {
        let update = self.offered_update()?;
        let downloaded = locked(&self.downloaded)
            .take()
            .ok_or(UpdateProblem::NothingDownloaded)?;
        let (fallback_progress, _unwatched) = mpsc::channel();
        let outcome = photorig_update::install_with_disk_image_fallback(
            &self.feed,
            &update,
            downloaded,
            &fallback_progress,
        )?;
        match outcome {
            InstallOutcome::ReadyToRelaunch(relaunch) => Ok(Installed::ReadyToStart(relaunch)),
            InstallOutcome::DiskImageOpened { path } => Ok(Installed::DiskImageOpened { path }),
        }
    }

    fn start_new_version(&self, relaunch: &Relaunch) -> Result<(), UpdateProblem> {
        photorig_update::start_installed_version(relaunch)?;
        Ok(())
    }
}

fn is_a_release_build() -> bool {
    !cfg!(debug_assertions) && photorig_update::is_release_version(VERSION)
}

fn offer_of(update: &AvailableUpdate) -> UpdateOffer {
    UpdateOffer {
        version: update.version.clone(),
        notes: readable_release_notes(&update.notes),
    }
}

fn locked<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
