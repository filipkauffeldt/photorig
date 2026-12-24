use std::path::PathBuf;

use photorig_update::DownloadProgress;

use crate::update_source::{OfferKind, UpdateOffer};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    CheckFailed(String),
    Available(UpdateOffer),
    Downloading {
        offer: UpdateOffer,
        progress: DownloadProgress,
    },
    ReadyToRestart(UpdateOffer),
    Installing(UpdateOffer),
    Installed(UpdateOffer),
    Failed {
        offer: UpdateOffer,
        message: String,
    },
    DiskImageOpened {
        offer: UpdateOffer,
        path: PathBuf,
    },
}

impl UpdateStatus {
    pub(crate) fn is_busy(&self) -> bool {
        matches!(
            self,
            UpdateStatus::Checking
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Installing(_)
                | UpdateStatus::Installed(_)
        )
    }

    pub(crate) fn offer(&self) -> Option<&UpdateOffer> {
        match self {
            UpdateStatus::Available(offer)
            | UpdateStatus::Downloading { offer, .. }
            | UpdateStatus::ReadyToRestart(offer)
            | UpdateStatus::Installing(offer)
            | UpdateStatus::Installed(offer)
            | UpdateStatus::Failed { offer, .. }
            | UpdateStatus::DiskImageOpened { offer, .. } => Some(offer),
            UpdateStatus::Idle
            | UpdateStatus::Checking
            | UpdateStatus::UpToDate
            | UpdateStatus::CheckFailed(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestartWait {
    Nothing,
    Ingest,
    Uploads,
    RunningWork,
    UnsavedMetadata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdatePlace {
    Notice,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateAction {
    Update,
    SwitchToMain,
    TryAgain,
    RestartToUpdate,
    WhatsNew,
    Later,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateReading {
    pub(crate) line: String,
    pub(crate) is_failure: bool,
    pub(crate) percent: Option<u8>,
    pub(crate) actions: Vec<UpdateAction>,
}

pub(crate) fn read_update_status(
    status: &UpdateStatus,
    place: UpdatePlace,
    restart_wait: RestartWait,
    running_name: &str,
) -> Option<UpdateReading> {
    match (status, place) {
        (UpdateStatus::Idle, _) => None,
        (
            UpdateStatus::Checking | UpdateStatus::UpToDate | UpdateStatus::CheckFailed(_),
            UpdatePlace::Notice,
        ) => None,
        (UpdateStatus::Checking, UpdatePlace::About) => Some(plain("Checking for updates…")),
        (UpdateStatus::UpToDate, UpdatePlace::About) => {
            Some(plain(format!("{running_name} is up to date")))
        }
        (UpdateStatus::CheckFailed(message), UpdatePlace::About) => {
            Some(failure(format!("Couldn't check: {message}"), Vec::new()))
        }
        (UpdateStatus::Available(offer), _) => Some(offering(
            available_line(offer),
            accept_action(offer, place),
            offer,
            place,
        )),
        (UpdateStatus::Downloading { offer, progress }, _) => Some(UpdateReading {
            percent: percent_downloaded(progress),
            ..plain(format!("Downloading {}…", offer.name))
        }),
        (UpdateStatus::ReadyToRestart(offer), _) => Some(offering(
            ready_line(offer, restart_wait),
            Some(UpdateAction::RestartToUpdate),
            offer,
            place,
        )),
        (UpdateStatus::Installing(offer), _) => Some(plain(format!("Installing {}…", offer.name))),
        (UpdateStatus::Installed(offer), _) => Some(plain(starts_line(offer, restart_wait))),
        (UpdateStatus::Failed { offer, message }, _) => Some(failure(
            failed_line(offer, message),
            later_where_it_can_be_put_off(vec![UpdateAction::TryAgain], place),
        )),
        (UpdateStatus::DiskImageOpened { offer, path }, _) => Some(UpdateReading {
            actions: later_where_it_can_be_put_off(Vec::new(), place),
            ..plain(format!(
                "{} is in your Downloads folder as {}, and it is open.",
                offer.name,
                crate::library::file_name(path)
            ))
        }),
    }
}

fn plain(line: impl Into<String>) -> UpdateReading {
    UpdateReading {
        line: line.into(),
        is_failure: false,
        percent: None,
        actions: Vec::new(),
    }
}

fn failure(line: String, actions: Vec<UpdateAction>) -> UpdateReading {
    UpdateReading {
        is_failure: true,
        actions,
        ..plain(line)
    }
}

fn offering(
    line: String,
    primary: Option<UpdateAction>,
    offer: &UpdateOffer,
    place: UpdatePlace,
) -> UpdateReading {
    let whats_new = (!offer.notes.is_empty()).then_some(UpdateAction::WhatsNew);
    let actions = primary.into_iter().chain(whats_new).collect();
    UpdateReading {
        actions: later_where_it_can_be_put_off(actions, place),
        ..plain(line)
    }
}

fn available_line(offer: &UpdateOffer) -> String {
    match offer.kind {
        OfferKind::Release => format!("{} is available.", offer.name),
        OfferKind::DevBuild => format!("Newer build of {}", offer.name),
        OfferKind::MainAfter {
            closed_pull_request,
        } => format!("#{closed_pull_request} was merged or closed"),
    }
}

// In About a Dev build is accepted by the button beside the build picker.
fn accept_action(offer: &UpdateOffer, place: UpdatePlace) -> Option<UpdateAction> {
    match (offer.kind, place) {
        (OfferKind::Release, _) => Some(UpdateAction::Update),
        (_, UpdatePlace::About) => None,
        (OfferKind::DevBuild, UpdatePlace::Notice) => Some(UpdateAction::Update),
        (OfferKind::MainAfter { .. }, UpdatePlace::Notice) => Some(UpdateAction::SwitchToMain),
    }
}

fn failed_line(offer: &UpdateOffer, message: &str) -> String {
    let verb = match offer.kind {
        OfferKind::Release => "update",
        OfferKind::DevBuild | OfferKind::MainAfter { .. } => "switch",
    };
    format!("Couldn't {verb} to {}: {message}", offer.name)
}

fn finish_phrase(restart_wait: RestartWait) -> Option<&'static str> {
    match restart_wait {
        RestartWait::Nothing => None,
        RestartWait::Ingest => Some("once ingest finishes"),
        RestartWait::Uploads => Some("once uploads finish"),
        RestartWait::RunningWork => Some("once running work finishes"),
        RestartWait::UnsavedMetadata => Some("once metadata is saved"),
    }
}

fn ready_line(offer: &UpdateOffer, restart_wait: RestartWait) -> String {
    match finish_phrase(restart_wait) {
        Some(ending) => format!("{} is ready to install {ending}.", offer.name),
        None => format!("{} is ready to install.", offer.name),
    }
}

fn starts_line(offer: &UpdateOffer, restart_wait: RestartWait) -> String {
    match finish_phrase(restart_wait) {
        Some(ending) => format!("{} starts {ending}.", offer.name),
        None => format!("{} is starting.", offer.name),
    }
}

fn later_where_it_can_be_put_off(
    mut actions: Vec<UpdateAction>,
    place: UpdatePlace,
) -> Vec<UpdateAction> {
    if place == UpdatePlace::Notice {
        actions.push(UpdateAction::Later);
    }
    actions
}

fn percent_downloaded(progress: &DownloadProgress) -> Option<u8> {
    let total = progress.total_bytes.filter(|&total| total > 0)?;
    let received = progress.received_bytes.min(total);
    let percent = received.saturating_mul(100) / total;
    Some(u8::try_from(percent).expect("a share of the total is at most 100 percent"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer_with_notes(notes: &str) -> UpdateOffer {
        UpdateOffer {
            name: "PhotoRig 0.2.0".to_owned(),
            notes: notes.to_owned(),
            kind: OfferKind::Release,
        }
    }

    fn actions(status: &UpdateStatus, place: UpdatePlace) -> Vec<UpdateAction> {
        read_update_status(status, place, RestartWait::Nothing, "PhotoRig")
            .map(|reading| reading.actions)
            .unwrap_or_default()
    }

    #[test]
    fn an_available_update_offers_update_whats_new_and_later_only_in_the_notice() {
        let available = UpdateStatus::Available(offer_with_notes("• Faster previews"));

        assert_eq!(
            actions(&available, UpdatePlace::Notice),
            [
                UpdateAction::Update,
                UpdateAction::WhatsNew,
                UpdateAction::Later
            ]
        );
        assert_eq!(
            actions(&available, UpdatePlace::About),
            [UpdateAction::Update, UpdateAction::WhatsNew]
        );
    }

    #[test]
    fn whats_new_is_offered_only_when_there_are_notes() {
        let ready = UpdateStatus::ReadyToRestart(offer_with_notes(""));

        assert_eq!(
            actions(&ready, UpdatePlace::Notice),
            [UpdateAction::RestartToUpdate, UpdateAction::Later]
        );
    }

    #[test]
    fn the_notice_and_about_read_the_same_line() {
        let statuses = [
            UpdateStatus::Available(offer_with_notes("")),
            UpdateStatus::ReadyToRestart(offer_with_notes("")),
            UpdateStatus::Installed(offer_with_notes("")),
            UpdateStatus::Failed {
                offer: offer_with_notes(""),
                message: "the update server took too long to answer".to_owned(),
            },
        ];
        for status in statuses {
            let notice = read_update_status(
                &status,
                UpdatePlace::Notice,
                RestartWait::Nothing,
                "PhotoRig",
            );
            let about = read_update_status(
                &status,
                UpdatePlace::About,
                RestartWait::Nothing,
                "PhotoRig",
            );
            assert_eq!(
                notice.map(|reading| reading.line),
                about.map(|reading| reading.line)
            );
        }
    }

    #[test]
    fn a_download_reads_its_percent_once_the_size_is_known() {
        let downloading = |received_bytes, total_bytes| UpdateStatus::Downloading {
            offer: offer_with_notes(""),
            progress: DownloadProgress {
                received_bytes,
                total_bytes,
            },
        };
        let percent = |status: UpdateStatus| {
            read_update_status(
                &status,
                UpdatePlace::Notice,
                RestartWait::Nothing,
                "PhotoRig",
            )
            .and_then(|reading| reading.percent)
        };

        assert_eq!(percent(downloading(2_500, Some(10_000))), Some(25));
        assert_eq!(percent(downloading(10_000, Some(10_000))), Some(100));
        assert_eq!(percent(downloading(2_500, None)), None);
        assert_eq!(percent(downloading(0, Some(0))), None);
    }

    #[test]
    fn checking_results_stay_out_of_the_notice() {
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::Checking,
            UpdateStatus::UpToDate,
            UpdateStatus::CheckFailed("offline".to_owned()),
        ] {
            assert_eq!(
                read_update_status(
                    &status,
                    UpdatePlace::Notice,
                    RestartWait::Nothing,
                    "PhotoRig"
                ),
                None
            );
        }
    }

    #[test]
    fn a_failure_offers_try_again_and_an_opened_disk_image_names_its_file() {
        let failed = UpdateStatus::Failed {
            offer: offer_with_notes(""),
            message: "can't reach the update server: offline".to_owned(),
        };
        let opened = UpdateStatus::DiskImageOpened {
            offer: offer_with_notes(""),
            path: PathBuf::from("/Users/someone/Downloads/photorig-0.2.0-mac-arm64.dmg"),
        };

        assert_eq!(
            actions(&failed, UpdatePlace::About),
            [UpdateAction::TryAgain]
        );
        assert_eq!(
            read_update_status(
                &opened,
                UpdatePlace::About,
                RestartWait::Nothing,
                "PhotoRig"
            )
            .map(|reading| reading.line),
            Some(
                "PhotoRig 0.2.0 is in your Downloads folder as photorig-0.2.0-mac-arm64.dmg, \
                 and it is open."
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_ready_update_names_the_work_it_waits_for() {
        let ready = UpdateStatus::ReadyToRestart(offer_with_notes(""));

        for (wait, line) in [
            (RestartWait::Nothing, "PhotoRig 0.2.0 is ready to install."),
            (
                RestartWait::Ingest,
                "PhotoRig 0.2.0 is ready to install once ingest finishes.",
            ),
            (
                RestartWait::Uploads,
                "PhotoRig 0.2.0 is ready to install once uploads finish.",
            ),
            (
                RestartWait::RunningWork,
                "PhotoRig 0.2.0 is ready to install once running work finishes.",
            ),
        ] {
            let reading = read_update_status(&ready, UpdatePlace::About, wait, "PhotoRig").unwrap();
            assert_eq!(reading.line, line);
        }
    }

    #[test]
    fn an_installed_update_names_the_work_it_starts_after() {
        let installed = UpdateStatus::Installed(offer_with_notes(""));

        for (wait, line) in [
            (
                RestartWait::Ingest,
                "PhotoRig 0.2.0 starts once ingest finishes.",
            ),
            (
                RestartWait::Uploads,
                "PhotoRig 0.2.0 starts once uploads finish.",
            ),
            (
                RestartWait::RunningWork,
                "PhotoRig 0.2.0 starts once running work finishes.",
            ),
        ] {
            let reading =
                read_update_status(&installed, UpdatePlace::Notice, wait, "PhotoRig").unwrap();
            assert_eq!(reading.line, line);
        }
    }

    #[test]
    fn a_dev_build_is_named_and_is_accepted_from_the_notice_not_from_the_about_line() {
        let dev_offer = |kind| UpdateOffer {
            name: "#284 Copy a crop".to_owned(),
            notes: String::new(),
            kind,
        };
        let closed = OfferKind::MainAfter {
            closed_pull_request: 249,
        };
        for (kind, line, accept) in [
            (
                OfferKind::DevBuild,
                "Newer build of #284 Copy a crop",
                UpdateAction::Update,
            ),
            (
                closed,
                "#249 was merged or closed",
                UpdateAction::SwitchToMain,
            ),
        ] {
            let available = UpdateStatus::Available(dev_offer(kind));
            let read = |place| {
                read_update_status(&available, place, RestartWait::Nothing, "main").unwrap()
            };
            assert_eq!(read(UpdatePlace::Notice).line, line);
            assert_eq!(
                actions(&available, UpdatePlace::Notice),
                [accept, UpdateAction::Later]
            );
            assert_eq!(actions(&available, UpdatePlace::About), []);
        }
        let failed = UpdateStatus::Failed {
            offer: dev_offer(OfferKind::DevBuild),
            message: "that build is gone, check again".to_owned(),
        };
        let up_to_date = UpdateStatus::UpToDate;
        for (status, line) in [
            (
                failed,
                "Couldn't switch to #284 Copy a crop: that build is gone, check again",
            ),
            (up_to_date, "main is up to date"),
        ] {
            let reading =
                read_update_status(&status, UpdatePlace::About, RestartWait::Nothing, "main");
            assert_eq!(reading.unwrap().line, line);
        }
    }
}
