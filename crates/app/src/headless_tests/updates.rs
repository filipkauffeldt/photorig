use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use photorig_core::{Action, CardId, Channel, channel};
use photorig_transfer::{Credential, JobId, Protocol, ResolvedDestination};
use photorig_update::{
    DevBuild, DevIdentity, DevList, DevPullRequest, DevSource, DownloadProgress, Relaunch,
    UpdateError,
};
use rune::{Key, Shell};

use super::*;
use crate::ingest::{CardRun, Media};
use crate::send::SendOptions;
use crate::state::{JobProgress, Overlay, SettingsTab, UpdateStatus};
use crate::update_source::{
    Installed, OfferKind, SuppliedUpdateSource, UpdateOffer, UpdateProblem, UpdateSource,
};

const NOTES: &str = "• Faster previews (#123)";
const OPENED_DISK_IMAGE: &str = "photorig-0.2.0-mac-arm64.dmg";

#[derive(Default)]
struct CountingUpdates {
    offer: Option<UpdateOffer>,
    unreachable: bool,
    downloads_that_fail: AtomicUsize,
    holds_downloads: AtomicBool,
    holds_install: AtomicBool,
    opens_a_disk_image: bool,
    checks: AtomicUsize,
    downloads: AtomicUsize,
    installs: AtomicUsize,
    installs_returned: AtomicUsize,
    starts: AtomicUsize,
    dev: Option<(DevIdentity, Arc<DevList>)>,
    chosen: Mutex<Vec<DevSource>>,
}

impl CountingUpdates {
    fn offering(version: &str) -> Self {
        Self {
            offer: Some(UpdateOffer {
                name: format!("PhotoRig {version}"),
                notes: NOTES.to_owned(),
                kind: OfferKind::Release,
            }),
            ..Self::default()
        }
    }

    fn up_to_date() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn unreachable() -> Arc<Self> {
        Arc::new(Self {
            unreachable: true,
            ..Self::default()
        })
    }

    fn without_notes(self) -> Self {
        let offer = self.offer.map(|offer| UpdateOffer {
            notes: String::new(),
            ..offer
        });
        Self { offer, ..self }
    }

    fn requests(&self) -> usize {
        self.checks.load(Ordering::SeqCst)
            + self.downloads.load(Ordering::SeqCst)
            + self.installs.load(Ordering::SeqCst)
    }

    fn wait_while_downloads_are_held(&self) {
        while self.holds_downloads.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn release_downloads(&self) {
        self.holds_downloads.store(false, Ordering::SeqCst);
    }

    fn wait_while_installs_are_held(&self) {
        while self.holds_install.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn release_installs(&self) {
        self.holds_install.store(false, Ordering::SeqCst);
    }
}

impl UpdateSource for CountingUpdates {
    fn check(&self) -> Result<Option<UpdateOffer>, UpdateProblem> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        if self.unreachable {
            return Err(UpdateProblem::Update(UpdateError::Unreachable {
                message: "connection refused".to_owned(),
            }));
        }
        Ok(self.offer.clone())
    }

    fn download(&self, progress: &Sender<DownloadProgress>) -> Result<(), UpdateProblem> {
        self.downloads.fetch_add(1, Ordering::SeqCst);
        let halfway = DownloadProgress {
            received_bytes: 5_000_000,
            total_bytes: Some(10_000_000),
        };
        progress.send(halfway).ok();
        self.wait_while_downloads_are_held();
        let fails = (self.downloads_that_fail)
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        match fails {
            true => Err(UpdateProblem::Update(UpdateError::SignatureMismatch)),
            false => Ok(()),
        }
    }

    fn install(&self) -> Result<Installed, UpdateProblem> {
        self.installs.fetch_add(1, Ordering::SeqCst);
        self.wait_while_installs_are_held();
        self.installs_returned.fetch_add(1, Ordering::SeqCst);
        match self.opens_a_disk_image {
            true => Ok(Installed::DiskImageOpened {
                path: PathBuf::from("Downloads").join(OPENED_DISK_IMAGE),
            }),
            false => Ok(Installed::ReadyToStart(Relaunch {
                program: PathBuf::from("PhotoRig"),
                arguments: Vec::new(),
            })),
        }
    }

    fn start_new_version(&self, _relaunch: &Relaunch) -> Result<(), UpdateProblem> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn running_dev_build(&self) -> Option<DevIdentity> {
        self.dev.as_ref().map(|(running, _)| running.clone())
    }

    fn dev_list(&self) -> Option<Arc<DevList>> {
        let checked = self.checks.load(Ordering::SeqCst) > 0;
        (self.dev.as_ref().filter(|_| checked)).map(|(_, list)| list.clone())
    }

    fn choose(&self, build: DevSource) -> Result<UpdateOffer, UpdateProblem> {
        self.chosen.lock().unwrap().push(build);
        Ok(UpdateOffer {
            name: crate::dev_builds::name_of(build, self.dev_list().as_deref()),
            notes: String::new(),
            kind: OfferKind::DevBuild,
        })
    }
}

fn launch_checking(source: &Arc<CountingUpdates>, config: TempDir) -> Harness {
    let supplied: Arc<dyn UpdateSource> = source.clone();
    let options = Options {
        synthetic_count: 5,
        update_source: Some(SuppliedUpdateSource(supplied)),
        ..Options::default()
    };
    launch_with_config(options, config)
}

fn config_with_startup_checks(checks: bool) -> TempDir {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("settings.toml"),
        format!("[updates]\ncheck_at_startup = {checks}\n"),
    )
    .unwrap();
    config
}

fn restart_checking(app: Harness, source: &Arc<CountingUpdates>) -> Harness {
    let Harness { runtime, config } = app;
    drop(runtime);
    launch_checking(source, config)
}

fn open_about(app: &mut Harness) {
    app.command_key(',');
    app.click("tab-about");
}

fn asks_about_updates(app: &Harness) -> bool {
    matches!(app.state().overlay.top, Overlay::UpdateQuestion)
}

fn wait_for_status(app: &mut Harness, awaited: &str, done: fn(&UpdateStatus) -> bool) {
    app.wait_until(awaited, |state| done(&state.updates.status));
}

fn let_any_stray_work_finish(app: &mut Harness) {
    for _ in 0..50 {
        app.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn no_update_request_is_made_until_the_user_says_yes() {
    let source = Arc::new(CountingUpdates::offering("0.2.0"));
    let mut app = launch_checking(&source, tempfile::tempdir().unwrap());
    assert!(asks_about_updates(&app));
    assert!(app.shows_text(
        "PhotoRig asks GitHub once at startup whether a newer version exists. \
         Nothing about you or your photos is sent."
    ));

    app.press(Key::Escape);
    let_any_stray_work_finish(&mut app);
    assert!(!asks_about_updates(&app));
    assert!(!app.saved_settings().contains("check_at_startup"));

    let mut app = restart_checking(app, &source);
    assert!(asks_about_updates(&app));
    app.click("dont-check-updates");
    assert!(app.saved_settings().contains("check_at_startup = false"));

    let mut app = restart_checking(app, &source);
    let_any_stray_work_finish(&mut app);
    assert!(!asks_about_updates(&app));
    assert_eq!(source.requests(), 0);
}

#[test]
fn neither_answer_is_chosen_by_return_or_space() {
    let source = CountingUpdates::up_to_date();
    let mut app = launch_checking(&source, tempfile::tempdir().unwrap());

    app.press(Key::Enter);
    app.type_text(" ");
    let_any_stray_work_finish(&mut app);

    assert!(asks_about_updates(&app));
    assert!(!app.saved_settings().contains("check_at_startup"));
    assert_eq!(source.requests(), 0);
}

#[test]
fn tab_reaches_both_answers() {
    let source = CountingUpdates::up_to_date();
    let mut app = launch_checking(&source, tempfile::tempdir().unwrap());

    app.press(Key::Tab);
    app.press(Key::Tab);
    app.type_text(" ");

    assert!(app.saved_settings().contains("check_at_startup = true"));
    assert!(!asks_about_updates(&app));
}

#[test]
fn choosing_to_check_at_startup_is_saved_and_checks_once_per_start() {
    let source = CountingUpdates::up_to_date();
    let mut app = launch_checking(&source, tempfile::tempdir().unwrap());

    app.click("check-updates-at-startup");
    wait_for_status(&mut app, "the first check", |status| {
        *status == UpdateStatus::UpToDate
    });
    assert!(app.saved_settings().contains("check_at_startup = true"));
    assert!(!asks_about_updates(&app));

    let mut app = restart_checking(app, &source);
    wait_for_status(&mut app, "the startup check", |status| {
        *status == UpdateStatus::UpToDate
    });
    assert!(!asks_about_updates(&app));
    assert_eq!(source.checks.load(Ordering::SeqCst), 2);
}

#[test]
fn check_for_updates_works_with_the_startup_switch_off() {
    let source = CountingUpdates::up_to_date();
    let mut app = launch_checking(&source, config_with_startup_checks(false));
    open_about(&mut app);
    assert_eq!(source.requests(), 0);

    app.click("check-for-updates");
    wait_for_status(&mut app, "the check", |status| {
        *status == UpdateStatus::UpToDate
    });

    assert!(app.shows_text("PhotoRig is up to date"));
    assert_eq!(source.checks.load(Ordering::SeqCst), 1);
}

#[test]
fn the_startup_switch_saves_the_choice_without_checking() {
    let source = CountingUpdates::up_to_date();
    let mut app = launch_checking(&source, config_with_startup_checks(false));
    open_about(&mut app);

    app.click("update-startup-switch");
    assert!(app.saved_settings().contains("check_at_startup = true"));
    app.click("update-startup-switch");
    assert!(app.saved_settings().contains("check_at_startup = false"));

    let_any_stray_work_finish(&mut app);
    assert_eq!(source.requests(), 0);
}

#[test]
fn a_failed_check_reads_as_one_line() {
    let source = CountingUpdates::unreachable();
    let mut app = launch_checking(&source, config_with_startup_checks(false));
    open_about(&mut app);

    app.click("check-for-updates");
    wait_for_status(&mut app, "the failed check", |status| {
        matches!(status, UpdateStatus::CheckFailed(_))
    });

    assert!(app.shows_text("Couldn't check: can't reach the update server: connection refused"));
    assert!(!app.shows("about-update-start"));
}

#[test]
fn a_development_build_never_asks_and_shows_no_update_controls() {
    let mut app = synthetic(5);
    assert!(matches!(app.state().overlay.top, Overlay::None));

    open_about(&mut app);

    assert!(app.shows_text("Development build"));
    assert!(!app.shows("check-for-updates"));
}

#[test]
fn a_local_app_is_named_for_it_and_never_checks_for_updates() {
    let source = Arc::new(CountingUpdates::offering("0.2.0"));
    let supplied: Arc<dyn UpdateSource> = source.clone();
    let options = Options {
        channel: Channel::Local,
        synthetic_count: 5,
        update_source: Some(SuppliedUpdateSource(supplied)),
        ..Options::default()
    };

    let mut app = launch_with_config(options, config_with_startup_checks(true));

    let title = Channel::Local.window_title(channel::LOCAL_BRANCH);
    assert_eq!(app.window_title(), title);
    open_about(&mut app);
    assert!(app.shows_text("Development build"));
    assert!(!app.shows("check-for-updates"));
    assert_eq!(source.checks.load(Ordering::SeqCst), 0);
}

// PhotoRig Dev running a build of the given source, with main and #284 listed.
fn dev_updates(running: DevSource) -> CountingUpdates {
    let build = |commit: &str, built| DevBuild {
        commit: commit.repeat(40),
        built,
        run: 1,
        files: Vec::new(),
    };
    let pull_request = DevPullRequest {
        number: 284,
        title: "Copy a crop".to_owned(),
        build: Some(build("b", 200)),
    };
    let release = "dev-builds-101".to_owned();
    let list = DevList::new(300, release, Some(build("a", 200)), vec![pull_request]);
    let running = DevIdentity {
        source: running,
        commit: "c".repeat(40),
        built: 100,
    };
    CountingUpdates {
        dev: Some((running, Arc::new(list))),
        ..CountingUpdates::default()
    }
}

fn launch_dev(source: CountingUpdates, checks: bool) -> (Harness, Arc<CountingUpdates>) {
    let source = Arc::new(source);
    let supplied: Arc<dyn UpdateSource> = source.clone();
    let options = Options {
        channel: Channel::Dev,
        synthetic_count: 5,
        update_source: Some(SuppliedUpdateSource(supplied)),
        ..Options::default()
    };
    let app = launch_with_config(options, config_with_startup_checks(checks));
    (app, source)
}

fn pick_the_pull_request_in_about(app: &mut Harness) {
    open_about(app);
    app.click("check-for-updates");
    wait_for_status(app, "the list", |status| {
        matches!(status, UpdateStatus::UpToDate)
    });
    app.click("dev-build-trigger");
    app.click("dev-build-option-pr-284");
}

#[test]
fn switching_to_a_pull_request_takes_one_click() {
    let (mut app, source) = launch_dev(dev_updates(DevSource::Main), false);
    assert_eq!(source.requests(), 0);
    pick_the_pull_request_in_about(&mut app);

    app.click("switch-build");

    app.wait_until("the new build to start", |_| {
        source.starts.load(Ordering::SeqCst) == 1
    });
    assert_eq!(
        *source.chosen.lock().unwrap(),
        [DevSource::PullRequest(284)]
    );
    assert_eq!(source.installs.load(Ordering::SeqCst), 1);
}

#[test]
fn switching_while_work_runs_waits_to_be_asked_again() {
    let (mut app, source) = launch_dev(dev_updates(DevSource::Main), false);
    pick_the_pull_request_in_about(&mut app);
    let job = hold_a_batch_job(&mut app);

    app.click("switch-build");

    wait_for_status(&mut app, "the download", |status| {
        matches!(status, UpdateStatus::ReadyToRestart(_))
    });
    assert!(app.shows_text("#284 Copy a crop is ready to install once running work finishes."));
    assert_eq!(source.installs.load(Ordering::SeqCst), 0);
    job.finish();
}

#[test]
fn switching_does_not_restart_under_an_unsaved_destination() {
    let held = dev_updates(DevSource::Main);
    held.holds_downloads.store(true, Ordering::SeqCst);
    let (mut app, source) = launch_dev(held, false);
    pick_the_pull_request_in_about(&mut app);
    app.click("switch-build");

    app.runtime.update(|state, _| {
        state.open_settings(crate::state::SettingsTab::Upload);
        state.start_new_preset();
    });
    source.release_downloads();

    wait_for_status(&mut app, "the download", |status| {
        matches!(status, UpdateStatus::ReadyToRestart(_))
    });
    assert_eq!(source.installs.load(Ordering::SeqCst), 0);
}

#[test]
fn switching_does_not_restart_while_a_caption_is_being_typed() {
    let held = main_after_a_merged_pull_request();
    held.holds_downloads.store(true, Ordering::SeqCst);
    let (mut app, source) = launch_dev(held, true);
    app.wait_until("the update notice", |state| {
        matches!(state.updates.status, UpdateStatus::Available(_))
    });
    app.click("notice-update-switch-to-main");

    app.click("field-description");
    source.release_downloads();

    wait_for_status(&mut app, "the download", |status| {
        matches!(status, UpdateStatus::ReadyToRestart(_))
    });
    assert_eq!(source.installs.load(Ordering::SeqCst), 0);
}

fn main_after_a_merged_pull_request() -> CountingUpdates {
    let mut source = dev_updates(DevSource::PullRequest(249));
    source.offer = Some(UpdateOffer {
        name: "main".to_owned(),
        notes: String::new(),
        kind: OfferKind::MainAfter {
            closed_pull_request: 249,
        },
    });
    source
}

#[test]
fn a_merged_pull_request_is_offered_main_in_one_click() {
    let (mut app, source) = launch_dev(main_after_a_merged_pull_request(), true);
    app.wait_until("the update notice", |state| {
        matches!(state.updates.status, UpdateStatus::Available(_))
    });
    assert!(notice_says(&app, "#249 was merged or closed"));

    app.click("notice-update-switch-to-main");

    app.wait_until("the new build to start", |_| {
        source.starts.load(Ordering::SeqCst) == 1
    });
}

fn launch_with_a_startup_offer(source: CountingUpdates) -> (Harness, Arc<CountingUpdates>) {
    let source = Arc::new(source);
    let mut app = launch_checking(&source, config_with_startup_checks(true));
    app.wait_until("the update notice", |state| {
        matches!(state.updates.status, UpdateStatus::Available(_))
    });
    (app, source)
}

fn notice_says(app: &Harness, line: &str) -> bool {
    app.shows("update-notice") && app.shows_text(line)
}

fn download_from_the_notice(app: &mut Harness) {
    app.click("notice-update-start");
    wait_for_status(app, "the download", |status| {
        matches!(status, UpdateStatus::ReadyToRestart(_))
    });
}

fn launch_with_a_startup_offer_in(
    source: CountingUpdates,
    folder: &TempDir,
) -> (Harness, Arc<CountingUpdates>) {
    let source = Arc::new(source);
    let supplied: Arc<dyn UpdateSource> = source.clone();
    let options = Options {
        folder: Some(folder.path().to_owned()),
        update_source: Some(SuppliedUpdateSource(supplied)),
        ..Options::default()
    };
    let mut app = launch_with_config(options, config_with_startup_checks(true));
    app.wait_for_the_capture_facts();
    app.wait_until("the update notice", |state| {
        matches!(state.updates.status, UpdateStatus::Available(_))
    });
    (app, source)
}

fn a_destination() -> ResolvedDestination {
    ResolvedDestination {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".into(),
        port: 1,
        username: "photographer".into(),
        remote_directory: "/incoming".into(),
        passive_mode: true,
        credential: Credential::Password("secret".into()),
        pinned_certificate: None,
    }
}

fn hold_a_batch_job(app: &mut Harness) -> crate::state::BatchJobHandle {
    let started = Rc::new(RefCell::new(None));
    let slot = started.clone();
    app.runtime.update(move |state, _| {
        *slot.borrow_mut() = Some(state.batch_jobs.start(
            "Exporting to Finals",
            JobProgress::Determinate { done: 0, total: 10 },
            true,
        ));
    });
    app.settle();
    started.borrow_mut().take().expect("the job started")
}

#[test]
fn a_startup_check_that_finds_an_update_offers_update_whats_new_and_later() {
    let (mut app, source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));

    assert!(notice_says(&app, "PhotoRig 0.2.0 is available."));
    assert!(app.shows("notice-update-start"));
    assert!(app.shows("notice-update-notes"));
    assert!(app.shows("notice-update-later"));
    let_any_stray_work_finish(&mut app);
    assert_eq!(source.downloads.load(Ordering::SeqCst), 0);
    assert_eq!(source.installs.load(Ordering::SeqCst), 0);
}

#[test]
fn the_notice_stays_until_the_user_acts() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));

    for _ in 0..90 {
        app.runtime.frame(1.0);
    }
    app.settle();

    assert!(notice_says(&app, "PhotoRig 0.2.0 is available."));
}

#[test]
fn a_passing_toast_shows_beside_the_notice_without_replacing_it() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));

    app.runtime
        .update(|state, _| state.notices.show_notice("Copied".to_owned()));
    app.settle();

    assert!(app.shows_text("Copied"));
    assert!(notice_says(&app, "PhotoRig 0.2.0 is available."));
}

#[test]
fn update_downloads_with_its_percent_then_offers_restart() {
    let held = CountingUpdates::offering("0.2.0");
    held.holds_downloads.store(true, Ordering::SeqCst);
    let (mut app, source) = launch_with_a_startup_offer(held);

    app.click("notice-update-start");
    app.wait_until("the progress report", |state| {
        matches!(&state.updates.status, UpdateStatus::Downloading { progress, .. } if progress.received_bytes > 0)
    });
    assert!(notice_says(&app, "Downloading PhotoRig 0.2.0…"));
    assert!(app.shows_text("50%"));
    assert!(app.shows("notice-update-progress"));
    assert!(!app.shows("notice-update-later"));

    source.release_downloads();
    wait_for_status(&mut app, "the finished download", |status| {
        matches!(status, UpdateStatus::ReadyToRestart(_))
    });
    assert!(notice_says(&app, "PhotoRig 0.2.0 is ready to install."));
    assert!(app.shows("notice-update-restart"));
    assert!(app.shows("notice-update-notes"));
    assert!(app.shows("notice-update-later"));
    assert_eq!(source.installs.load(Ordering::SeqCst), 0);
}

#[test]
fn restart_to_update_installs_and_closes_the_window() {
    let (mut app, source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));
    download_from_the_notice(&mut app);

    app.click("notice-update-restart");
    app.wait_until("the install", |_| {
        source.installs.load(Ordering::SeqCst) == 1
    });
    let_any_stray_work_finish(&mut app);

    assert_eq!(source.downloads.load(Ordering::SeqCst), 1);
    assert_eq!(app.runtime.shell_request, Some(Shell::Close));
}

#[test]
fn restart_waits_for_unfinished_uploads_until_they_end() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));
    download_from_the_notice(&mut app);
    app.runtime.update(|state, _| {
        state
            .uploads
            .replace_jobs(vec![upload_job_view(4, "a.jpg")])
    });
    app.settle();

    assert!(app.is_disabled("notice-update-restart"));
    assert!(notice_says(
        &app,
        "PhotoRig 0.2.0 is ready to install once uploads finish."
    ));

    deliver_upload_event(
        &mut app,
        photorig_transfer::UploadEvent::Succeeded {
            job: JobId(4),
            file_name: "a.jpg".into(),
            remote_file_name: "a.jpg".into(),
        },
    );

    assert!(!app.is_disabled("notice-update-restart"));
    assert!(notice_says(&app, "PhotoRig 0.2.0 is ready to install."));
}

#[test]
fn restart_waits_for_a_batch_job_until_it_ends() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));
    download_from_the_notice(&mut app);

    let job = hold_a_batch_job(&mut app);
    assert!(app.is_disabled("notice-update-restart"));
    assert!(notice_says(
        &app,
        "PhotoRig 0.2.0 is ready to install once running work finishes."
    ));

    job.finish();
    app.settle();

    assert!(!app.is_disabled("notice-update-restart"));
    assert!(notice_says(&app, "PhotoRig 0.2.0 is ready to install."));
}

#[test]
fn work_started_while_the_update_installs_finishes_before_restarting() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let source = CountingUpdates::offering("0.2.0");
    source.holds_install.store(true, Ordering::SeqCst);
    let (mut app, source) = launch_with_a_startup_offer_in(source, &folder);
    download_from_the_notice(&mut app);

    app.click("notice-update-restart");
    app.wait_until("the install to begin", |_| {
        source.installs.load(Ordering::SeqCst) == 1
    });
    app.runtime.update(|state, _| {
        state.uploads.preparations.hold_back_preparation();
        state.select_several(vec![0]);
        state.send_selection(a_destination(), "agency", SendOptions::default(), false);
    });
    app.settle();
    assert_eq!(app.state().uploads.unfinished_count(), 1);
    let upload = app.state().uploads.jobs()[0].job;

    source.release_installs();
    app.wait_until("the install to return", |_| {
        source.installs_returned.load(Ordering::SeqCst) == 1
    });
    let_any_stray_work_finish(&mut app);

    assert_eq!(source.starts.load(Ordering::SeqCst), 0);
    assert_eq!(app.runtime.shell_request, None);
    assert!(matches!(
        app.state().updates.status,
        UpdateStatus::Installed(_)
    ));
    assert!(notice_says(
        &app,
        "PhotoRig 0.2.0 starts once uploads finish."
    ));

    app.runtime
        .update(|state, _| state.cancel_upload_job(upload));
    app.settle();

    assert_eq!(source.starts.load(Ordering::SeqCst), 1);
    assert_eq!(app.runtime.shell_request, Some(Shell::Close));
}

#[test]
fn restarting_saves_an_open_caption_before_the_new_version_starts() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let (mut app, source) =
        launch_with_a_startup_offer_in(CountingUpdates::offering("0.2.0"), &folder);
    download_from_the_notice(&mut app);
    app.command_key('i');
    app.type_text("saved before restart");

    app.runtime.update(|state, _| state.restart_to_update());
    app.wait_until("the new version to start", |_| {
        source.starts.load(Ordering::SeqCst) == 1
    });
    let_any_stray_work_finish(&mut app);

    let saved = photorig_meta::read_photo_metadata(&folder.path().join("a.jpg")).unwrap();
    assert_eq!(
        saved.fields.description.as_deref(),
        Some("saved before restart")
    );
}

#[test]
fn restart_waits_for_unsaved_metadata_until_a_retry_saves_it() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let (mut app, _source) =
        launch_with_a_startup_offer_in(CountingUpdates::offering("0.2.0"), &folder);
    download_from_the_notice(&mut app);
    app.wait_for_the_current_fields();
    let photo = folder.path().join("a.jpg");
    let readable = std::fs::read(&photo).unwrap();
    std::fs::write(&photo, b"no jpeg any more").unwrap();

    app.press(Key::Text("3".into()));
    app.wait_until("the failed save", |state| {
        !state.metadata.unsaved().is_empty()
    });

    assert!(app.is_disabled("notice-update-restart"));
    assert!(notice_says(
        &app,
        "PhotoRig 0.2.0 is ready to install once metadata is saved."
    ));

    std::fs::write(&photo, &readable).unwrap();
    app.click_at(app.labelled("button", "Retry"));
    app.wait_until("the retry", |state| state.metadata.unsaved().is_empty());

    assert!(!app.is_disabled("notice-update-restart"));
    assert!(notice_says(&app, "PhotoRig 0.2.0 is ready to install."));
}

#[test]
fn a_caption_that_fails_to_save_at_restart_keeps_the_app_open_until_a_retry_saves_it() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let (mut app, source) =
        launch_with_a_startup_offer_in(CountingUpdates::offering("0.2.0"), &folder);
    download_from_the_notice(&mut app);
    app.command_key('i');
    app.type_text("saved before restart");
    let photo = folder.path().join("a.jpg");
    let readable = std::fs::read(&photo).unwrap();
    std::fs::write(&photo, b"no jpeg any more").unwrap();

    app.runtime.update(|state, _| state.restart_to_update());
    app.wait_until("the install to return", |_| {
        source.installs_returned.load(Ordering::SeqCst) == 1
    });
    let_any_stray_work_finish(&mut app);

    assert_eq!(source.starts.load(Ordering::SeqCst), 0);
    assert_eq!(app.runtime.shell_request, None);
    assert!(app.shows_text("Metadata not saved: a.jpg"));
    assert!(notice_says(
        &app,
        "PhotoRig 0.2.0 starts once metadata is saved."
    ));

    std::fs::write(&photo, &readable).unwrap();
    app.click_at(app.labelled("button", "Retry"));
    app.wait_until("the new version to start", |_| {
        source.starts.load(Ordering::SeqCst) == 1
    });

    assert_eq!(app.runtime.shell_request, Some(Shell::Close));
    let saved = photorig_meta::read_photo_metadata(&photo).unwrap();
    assert_eq!(
        saved.fields.description.as_deref(),
        Some("saved before restart")
    );
}

#[test]
fn whats_new_opens_the_notes_in_a_sheet_that_escape_closes() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));

    app.click("notice-update-notes");
    assert!(matches!(app.state().overlay.top, Overlay::ReleaseNotes));
    assert!(app.shows_text("What's new in PhotoRig 0.2.0"));
    assert!(app.shows_text(NOTES));
    assert!(!app.shows("update-notice"));

    app.press(Key::Escape);
    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(app.shows("update-notice"));
}

#[test]
fn whats_new_from_about_closes_back_to_about() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));
    open_about(&mut app);

    app.click("about-update-notes");
    assert!(matches!(app.state().overlay.top, Overlay::ReleaseNotes));
    app.click("close-release-notes");

    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::About
    );
}

#[test]
fn whats_new_over_rename_keeps_the_typed_rename_text() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));
    app.runtime.update(|state, transaction| {
        state.select(0);
        state.apply(Action::RenameSelection, transaction);
    });
    app.settle();
    app.click("rename-template");
    app.type_text("kept");

    app.click("notice-update-notes");
    assert!(matches!(app.state().overlay.top, Overlay::ReleaseNotes));
    app.press(Key::Escape);

    assert!(matches!(app.state().overlay.top, Overlay::Rename(_)));
    assert!(rename_text_of_the_open_dialog(&mut app).is_some_and(|text| text.ends_with("kept")));
}

#[test]
fn whats_new_over_the_editor_closes_back_to_the_editor_then_settings() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));

    app.command_key(',');
    app.click("tab-metadata");
    app.click("template-edit");
    app.click("notice-update-notes");
    assert!(matches!(app.state().overlay.top, Overlay::ReleaseNotes));

    app.click("close-release-notes");
    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));

    app.click("editor-close");
    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    assert_eq!(
        app.state().overlay.settings_window().unwrap().tab,
        SettingsTab::Metadata
    );
}

#[test]
fn closing_the_window_from_release_notes_uncovers_the_edited_template_once() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));
    app.command_key(',');
    app.click("tab-metadata");
    app.click("template-edit");
    app.click("value-headline");
    app.type_text("Cup final");
    app.click("notice-update-notes");

    app.runtime.update(|state, _| {
        state.ask_before_closing();
    });
    app.settle();
    assert!(app.shows("unsaved-prompt"));
    app.click("unsaved-cancel");
    app.click("editor-close");
    app.click("unsaved-discard");

    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
}

#[test]
fn whats_new_after_escaping_the_whole_stack_closes_to_no_dialog() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));

    app.command_key(',');
    app.click("tab-metadata");
    app.click("template-edit");
    app.click("notice-update-notes");

    app.press(Key::Escape);
    assert!(matches!(
        app.state().overlay.top,
        Overlay::TemplateEditor(_)
    ));
    app.click("editor-close");
    assert!(matches!(app.state().overlay.top, Overlay::Settings(_)));
    app.press(Key::Escape);
    assert!(matches!(app.state().overlay.top, Overlay::None));

    app.click("notice-update-notes");
    app.press(Key::Escape);

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

fn rename_text_of_the_open_dialog(app: &mut Harness) -> Option<String> {
    let mut text = None;
    app.runtime.update(|state, _| {
        text = state
            .rename_template_mut()
            .map(|template| template.text.clone());
    });
    text
}

#[test]
fn whats_new_is_left_out_when_the_release_has_no_notes() {
    let (mut app, _source) =
        launch_with_a_startup_offer(CountingUpdates::offering("0.2.0").without_notes());
    assert!(!app.shows("notice-update-notes"));

    download_from_the_notice(&mut app);

    assert!(app.shows("notice-update-restart"));
    assert!(!app.shows("notice-update-notes"));
}

#[test]
fn later_closes_the_notice_for_this_run_and_about_still_offers_the_update() {
    let (mut app, source) = launch_with_a_startup_offer(CountingUpdates::offering("0.2.0"));

    app.click("notice-update-later");
    assert!(!app.shows("update-notice"));
    open_about(&mut app);

    assert!(app.shows_text("PhotoRig 0.2.0 is available."));
    assert!(app.shows("about-update-start"));
    assert!(app.shows("about-update-notes"));
    assert!(!app.shows("about-update-later"));
    app.press(Key::Escape);
    assert!(!app.shows("update-notice"));
    assert_eq!(source.downloads.load(Ordering::SeqCst), 0);
}

#[test]
fn about_shows_the_same_status_and_the_notice_waits_behind_it() {
    let held = CountingUpdates::offering("0.2.0");
    held.holds_downloads.store(true, Ordering::SeqCst);
    let (mut app, source) = launch_with_a_startup_offer(held);

    open_about(&mut app);
    assert!(app.shows_text("PhotoRig 0.2.0 is available."));
    assert!(!app.shows("update-notice"));
    app.click("about-update-start");
    wait_for_status(
        &mut app,
        "the progress report",
        |status| matches!(status, UpdateStatus::Downloading { progress, .. } if progress.received_bytes > 0),
    );
    assert!(app.is_disabled("check-for-updates"));

    source.release_downloads();
    wait_for_status(&mut app, "the download", |status| {
        matches!(status, UpdateStatus::ReadyToRestart(_))
    });
    assert!(app.shows("about-update-restart"));
    app.runtime.update(|state, _| {
        state
            .ingest
            .runs
            .push(CardRun::starting(CardId(1), "NIKON D5", Media::Xqd));
    });
    app.settle();
    assert!(app.is_disabled("about-update-restart"));

    app.press(Key::Escape);
    assert!(notice_says(
        &app,
        "PhotoRig 0.2.0 is ready to install once ingest finishes."
    ));
}

#[test]
fn a_failed_download_offers_try_again_which_downloads_again() {
    let failing_once = CountingUpdates::offering("0.2.0");
    failing_once.downloads_that_fail.store(1, Ordering::SeqCst);
    let (mut app, source) = launch_with_a_startup_offer(failing_once);

    app.click("notice-update-start");
    wait_for_status(&mut app, "the failed download", |status| {
        matches!(status, UpdateStatus::Failed { .. })
    });
    assert!(notice_says(
        &app,
        "Couldn't update to PhotoRig 0.2.0: the download's signature doesn't match, so it was discarded"
    ));
    assert!(app.shows("notice-update-later"));

    app.click("notice-update-try-again");
    wait_for_status(&mut app, "the second download", |status| {
        matches!(status, UpdateStatus::ReadyToRestart(_))
    });
    assert_eq!(source.downloads.load(Ordering::SeqCst), 2);
}

#[test]
fn an_opened_disk_image_says_where_it_is() {
    let (mut app, _source) = launch_with_a_startup_offer(CountingUpdates {
        opens_a_disk_image: true,
        ..CountingUpdates::offering("0.2.0")
    });
    download_from_the_notice(&mut app);

    app.click("notice-update-restart");
    wait_for_status(&mut app, "the opened disk image", |status| {
        matches!(status, UpdateStatus::DiskImageOpened { .. })
    });

    assert!(notice_says(
        &app,
        "PhotoRig 0.2.0 is in your Downloads folder as photorig-0.2.0-mac-arm64.dmg, and it is open."
    ));
    assert_eq!(app.runtime.shell_request, None);
    app.click("notice-update-later");
    assert!(!app.shows("update-notice"));
}

#[test]
fn a_manual_check_that_finds_an_update_shows_it_in_about_but_raises_no_notice() {
    let source = Arc::new(CountingUpdates::offering("0.2.0"));
    let mut app = launch_checking(&source, config_with_startup_checks(false));
    open_about(&mut app);

    app.click("check-for-updates");
    wait_for_status(&mut app, "the offer", |status| {
        matches!(status, UpdateStatus::Available(_))
    });
    app.press(Key::Escape);

    assert!(!app.shows("update-notice"));
}
