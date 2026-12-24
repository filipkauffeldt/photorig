use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc;

use crate::UpdateError;
use crate::check::{AvailableUpdate, UpdateCheck, check_for_update};
use crate::dev_list::{DevIdentity, dev_update, fetch_dev_list};
use crate::download::download_update;
use crate::feed::{UpdateFeed, test_feeds_allowed, test_updates_from_environment};
use crate::install::{InstallOutcome, install_with_disk_image_fallback, start_installed_version};
use crate::install_kind::install_kind_for_this_computer;

const REPORT_VARIABLE: &str = "PHOTORIG_UPDATE_SELF_TEST";
const AS_ROOT_VARIABLE: &str = "PHOTORIG_UPDATE_SELF_TEST_AS_ROOT";

struct SelfTestReport(PathBuf);

impl SelfTestReport {
    fn write(&self, line: &str) {
        let appended = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0)
            .and_then(|mut report| writeln!(report, "{line}"));
        if let Err(error) = appended {
            eprintln!("photorig: can't write the update self-test report: {error}");
        }
    }
}

/// A PhotoRig Dev with an identity takes the test list's build of main; any other app takes a
/// newer version from the test feed.
pub fn run_self_test_if_requested(
    running_version: &str,
    dev_build: Option<&DevIdentity>,
) -> Option<Result<(), UpdateError>> {
    let report = requested_self_test_report()?;
    let result = match dev_build {
        Some(running) => {
            report.write(&format!("started {} {}", running.source, running.commit));
            switch_to_the_listed_main(&report, running)
        }
        None => {
            report.write(&format!("started {running_version}"));
            update_to_the_test_feed(&report, running_version)
        }
    };
    if let Err(error) = &result {
        report.write(&format!("failed: {error}"));
    }
    Some(result)
}

pub(crate) fn self_test_runs_as_root() -> bool {
    test_feeds_allowed() && std::env::var_os(AS_ROOT_VARIABLE).is_some_and(|value| value == "1")
}

fn requested_self_test_report() -> Option<SelfTestReport> {
    if !test_feeds_allowed() {
        return None;
    }
    std::env::var_os(REPORT_VARIABLE)
        .filter(|value| !value.is_empty())
        .map(|value| SelfTestReport(PathBuf::from(value)))
}

fn update_to_the_test_feed(
    report: &SelfTestReport,
    running_version: &str,
) -> Result<(), UpdateError> {
    let test_updates = test_updates_from_environment()?.ok_or(UpdateError::MalformedTestUpdates)?;
    let feed = test_updates.feed()?;
    let install_kind = install_kind_for_this_computer()?;
    report.write(&format!("install kind {install_kind:?}"));
    match check_for_update(&feed, running_version, &install_kind)? {
        UpdateCheck::UpToDate => report.write("up to date"),
        UpdateCheck::Available(update) => install_and_relaunch(report, &feed, &update)?,
    }
    Ok(())
}

fn switch_to_the_listed_main(
    report: &SelfTestReport,
    running: &DevIdentity,
) -> Result<(), UpdateError> {
    let test_updates = test_updates_from_environment()?.ok_or(UpdateError::MalformedTestUpdates)?;
    let feed = test_updates.feed()?;
    let install_kind = install_kind_for_this_computer()?;
    report.write(&format!("install kind {install_kind:?}"));
    let list = fetch_dev_list(&feed)?;
    match list.main.filter(|build| build.commit != running.commit) {
        None => report.write("up to date"),
        Some(build) => {
            let update = dev_update(&feed, &list.release, &build, &install_kind)?;
            install_and_relaunch(report, &feed, &update)?;
        }
    }
    Ok(())
}

fn install_and_relaunch(
    report: &SelfTestReport,
    feed: &UpdateFeed,
    update: &AvailableUpdate,
) -> Result<(), UpdateError> {
    report.write(&format!("available {}", update.version));
    let (progress, _progress_reports) = mpsc::channel();
    let downloaded = download_update(feed, update, &progress)?;
    report.write(&format!("downloaded {}", update.version));
    match install_with_disk_image_fallback(feed, update, downloaded, &progress)? {
        InstallOutcome::ReadyToRelaunch(relaunch) => {
            report.write(&format!("relaunching {}", relaunch.program.display()));
            start_installed_version(&relaunch)?;
        }
        InstallOutcome::DiskImageOpened { path } => {
            report.write(&format!("opened disk image {}", path.display()));
        }
    }
    Ok(())
}
