use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photorig_core::Channel;
use photorig_update::{
    AvailableUpdate, DevIdentity, DevList, DevSource, DownloadProgress, DownloadedUpdate,
    InstallKind, InstallOutcome, Relaunch, UpdateCheck, UpdateError, UpdateFeed,
};

use crate::build_info::{self, VERSION};
use crate::dev_builds::{self, Suggestion};
use crate::release_notes::readable_release_notes;

pub(crate) trait UpdateSource: Send + Sync {
    fn check(&self) -> Result<Option<UpdateOffer>, UpdateProblem>;
    fn download(&self, progress: &Sender<DownloadProgress>) -> Result<(), UpdateProblem>;
    fn install(&self) -> Result<Installed, UpdateProblem>;
    fn start_new_version(&self, relaunch: &Relaunch) -> Result<(), UpdateProblem>;

    fn running_dev_build(&self) -> Option<DevIdentity> {
        None
    }

    fn dev_list(&self) -> Option<Arc<DevList>> {
        None
    }

    fn choose(&self, _build: DevSource) -> Result<UpdateOffer, UpdateProblem> {
        Err(UpdateProblem::NothingOffered)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateOffer {
    pub(crate) name: String,
    pub(crate) notes: String,
    pub(crate) kind: OfferKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OfferKind {
    Release,
    DevBuild,
    MainAfter { closed_pull_request: u32 },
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
    if channel == Channel::Local {
        return None;
    }
    if let Some(supplied) = supplied {
        return Some(supplied.0.clone());
    }
    if is_headless_or_bench_run {
        return None;
    }
    let updates = match channel {
        Channel::Release => FeedUpdates::for_this_release(),
        Channel::Dev => FeedUpdates::for_this_dev_build(build_info::dev_identity()?),
        Channel::Local => None,
    }?;
    Some(Arc::new(updates))
}

struct FeedUpdates {
    feed: UpdateFeed,
    follows: Follows,
    offered: Mutex<Option<AvailableUpdate>>,
    downloaded: Mutex<Option<DownloadedUpdate>>,
}

enum Follows {
    Releases {
        running_version: String,
    },
    DevBuilds {
        running: DevIdentity,
        list: Mutex<Option<Arc<DevList>>>,
    },
}

impl FeedUpdates {
    fn for_this_release() -> Option<Self> {
        let releases = |running_version: &str| Follows::Releases {
            running_version: running_version.to_owned(),
        };
        match test_updates()? {
            Some(test_updates) => Some(Self::new(
                test_feed(&test_updates)?,
                releases(&test_updates.pretend_version),
            )),
            None => {
                is_a_release_build().then(|| Self::new(UpdateFeed::releases(), releases(VERSION)))
            }
        }
    }

    fn for_this_dev_build(running: DevIdentity) -> Option<Self> {
        let feed = match test_updates()? {
            Some(test_updates) => test_feed(&test_updates)?,
            None if cfg!(debug_assertions) => return None,
            None => UpdateFeed::dev()?,
        };
        let follows = Follows::DevBuilds {
            running,
            list: Mutex::new(None),
        };
        Some(Self::new(feed, follows))
    }

    fn new(feed: UpdateFeed, follows: Follows) -> Self {
        Self {
            feed,
            follows,
            offered: Mutex::new(None),
            downloaded: Mutex::new(None),
        }
    }

    fn offered_update(&self) -> Result<AvailableUpdate, UpdateProblem> {
        locked(&self.offered)
            .clone()
            .ok_or(UpdateProblem::NothingOffered)
    }

    fn put_on_offer(&self, update: Option<AvailableUpdate>) {
        *locked(&self.offered) = update;
        *locked(&self.downloaded) = None;
    }

    fn check_releases(
        &self,
        running_version: &str,
        install_kind: &InstallKind,
    ) -> Result<Option<UpdateOffer>, UpdateProblem> {
        let check = photorig_update::check_for_update(&self.feed, running_version, install_kind)?;
        let offered = match check {
            UpdateCheck::UpToDate => None,
            UpdateCheck::Available(update) => Some(*update),
        };
        let offer = offered.as_ref().map(offer_of);
        self.put_on_offer(offered);
        Ok(offer)
    }

    fn check_dev_builds(
        &self,
        running: &DevIdentity,
        listed: &Mutex<Option<Arc<DevList>>>,
        install_kind: &InstallKind,
    ) -> Result<Option<UpdateOffer>, UpdateProblem> {
        let fetched = photorig_update::fetch_dev_list(&self.feed)?;
        let list = Arc::new(only_installable(fetched, &self.feed, install_kind));
        let suggestion = dev_builds::suggestion(running, &list)?;
        *locked(listed) = Some(list);
        self.put_on_offer(None);
        match suggestion {
            Suggestion::Nothing => Ok(None),
            Suggestion::NewerBuild(source) => self.choose(source).map(Some),
            Suggestion::MainAfter {
                closed_pull_request,
            } => self.choose(DevSource::Main).map(|offer| {
                Some(UpdateOffer {
                    kind: OfferKind::MainAfter {
                        closed_pull_request,
                    },
                    ..offer
                })
            }),
        }
    }
}

impl UpdateSource for FeedUpdates {
    fn check(&self) -> Result<Option<UpdateOffer>, UpdateProblem> {
        let install_kind = photorig_update::install_kind_for_this_computer()?;
        match &self.follows {
            Follows::Releases { running_version } => {
                self.check_releases(running_version, &install_kind)
            }
            Follows::DevBuilds { running, list } => {
                self.check_dev_builds(running, list, &install_kind)
            }
        }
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

    fn running_dev_build(&self) -> Option<DevIdentity> {
        match &self.follows {
            Follows::Releases { .. } => None,
            Follows::DevBuilds { running, .. } => Some(running.clone()),
        }
    }

    fn dev_list(&self) -> Option<Arc<DevList>> {
        match &self.follows {
            Follows::Releases { .. } => None,
            Follows::DevBuilds { list, .. } => locked(list).clone(),
        }
    }

    fn choose(&self, source: DevSource) -> Result<UpdateOffer, UpdateProblem> {
        let list = self.dev_list().ok_or(UpdateProblem::NothingOffered)?;
        let build = list.build_of(source).ok_or(UpdateProblem::NothingOffered)?;
        let install_kind = photorig_update::install_kind_for_this_computer()?;
        self.put_on_offer(Some(photorig_update::dev_update(
            &self.feed,
            &list.release,
            build,
            &install_kind,
        )?));
        Ok(UpdateOffer {
            name: dev_builds::name_of(source, Some(&list)),
            notes: String::new(),
            kind: OfferKind::DevBuild,
        })
    }
}

// A build without a package for this computer is listed, but can't be picked.
fn only_installable(mut list: DevList, feed: &UpdateFeed, install_kind: &InstallKind) -> DevList {
    let release = list.release.clone();
    let installs = |build: &photorig_update::DevBuild| {
        photorig_update::dev_update(feed, &release, build, install_kind).is_ok()
    };
    list.main.take_if(|build| !installs(build));
    for pull_request in &mut list.pull_requests {
        pull_request.build.take_if(|build| !installs(build));
    }
    list
}

fn test_updates() -> Option<Option<photorig_update::TestUpdates>> {
    photorig_update::test_updates_from_environment()
        .map_err(|error| eprintln!("updates: {error}"))
        .ok()
}

fn test_feed(test_updates: &photorig_update::TestUpdates) -> Option<UpdateFeed> {
    test_updates
        .feed()
        .map_err(|error| eprintln!("updates: {error}"))
        .ok()
}

fn is_a_release_build() -> bool {
    !cfg!(debug_assertions) && photorig_update::is_release_version(VERSION)
}

fn offer_of(update: &AvailableUpdate) -> UpdateOffer {
    UpdateOffer {
        name: format!("PhotoRig {}", update.version),
        notes: readable_release_notes(&update.notes),
        kind: OfferKind::Release,
    }
}

fn locked<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use photorig_update::{DevBuild, DevFile, DevPullRequest};

    use super::*;

    #[test]
    fn a_build_without_a_package_for_this_computer_cannot_be_picked() {
        let (address, key) = photorig_update::dev_address_and_key(Channel::Dev).unwrap();
        let feed = UpdateFeed::new(address, key).unwrap();
        let build = |format: &str| DevBuild {
            commit: "a".repeat(40),
            built: 1,
            run: 1,
            files: vec![DevFile {
                format: format.to_owned(),
                name: "photorig-dev-build".to_owned(),
                size: 1,
                sha256: "a".repeat(64),
                signature: String::new(),
            }],
        };
        let mac_only = DevPullRequest {
            number: 284,
            title: "Copy a crop".to_owned(),
            build: Some(build("dmg")),
        };
        let release = "dev-builds-101".to_owned();
        let list = DevList::new(1, release, Some(build("nsis")), vec![mac_only]);

        let list = only_installable(list, &feed, &InstallKind::WindowsInstaller);

        assert!(list.main.is_some());
        assert_eq!(list.pull_requests[0].build, None);
        let updates = FeedUpdates::new(
            feed,
            Follows::DevBuilds {
                running: DevIdentity {
                    source: DevSource::Main,
                    commit: "a".repeat(40),
                    built: 1,
                },
                list: Mutex::new(Some(Arc::new(list))),
            },
        );
        let choice = updates.choose(DevSource::PullRequest(284));
        assert!(matches!(choice, Err(UpdateProblem::NothingOffered)));
    }
}
