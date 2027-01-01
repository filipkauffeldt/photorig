use std::sync::{Arc, mpsc};

use photorig_core::Channel;
use photorig_update::{DevIdentity, DownloadProgress, Relaunch};
use rune::{Tx, Waker};

use super::update_status::{RestartWait, UpdateStatus};
use super::{Overlay, State};
use crate::inbox::{Inbox, Post};
use crate::update_source::{Installed, UpdateOffer, UpdateProblem, UpdateSource};

enum UpdateMessage {
    Checked {
        at_startup: bool,
        outcome: Result<Option<UpdateOffer>, UpdateProblem>,
    },
    Downloading(DownloadProgress),
    Downloaded(Result<(), UpdateProblem>),
    Installed(Result<Installed, UpdateProblem>),
}

#[derive(Default)]
pub(crate) struct Updates {
    source: Option<Arc<dyn UpdateSource>>,
    pub(crate) status: UpdateStatus,
    pub(crate) notice_shown: bool,
    ready_to_start: Option<Relaunch>,
    inbox: Inbox<UpdateMessage>,
    pub(crate) running_dev_build: Option<DevIdentity>,
}

impl Updates {
    pub(crate) fn can_check(&self) -> bool {
        self.source.is_some()
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    pub(crate) fn use_source(&mut self, source: Arc<dyn UpdateSource>) {
        self.running_dev_build = source.running_dev_build();
        self.source = Some(source);
    }

    pub(crate) fn running_name(&self) -> &'static str {
        match self.running_dev_build {
            Some(_) => Channel::Dev.app_name(),
            None => Channel::Release.app_name(),
        }
    }

    pub(crate) fn check_for_updates_now(&mut self) {
        self.start_update_check(false);
    }

    fn start_update_check(&mut self, at_startup: bool) {
        let Some(source) = self.idle_update_source() else {
            return;
        };
        self.status = UpdateStatus::Checking;
        let post = self.inbox.post();
        let started = spawn_update_work("check", move || {
            let outcome = source.check();
            post.send(UpdateMessage::Checked {
                at_startup,
                outcome,
            });
        });
        self.note_unstarted_update_work(started);
    }

    pub(crate) fn download_offered_update(&mut self) {
        let Some(offer) = self.status.offer().cloned() else {
            return;
        };
        let Some(source) = self.idle_update_source() else {
            return;
        };
        self.status = UpdateStatus::Downloading {
            offer,
            progress: DownloadProgress {
                received_bytes: 0,
                total_bytes: None,
            },
        };
        let post = self.inbox.post();
        let started = spawn_update_work("download", move || {
            let outcome = download_reporting_progress(source.as_ref(), &post);
            post.send(UpdateMessage::Downloaded(outcome));
        });
        self.note_unstarted_update_work(started);
    }

    fn apply_update_message(&mut self, message: UpdateMessage) {
        match message {
            UpdateMessage::Checked {
                at_startup,
                outcome,
            } => self.note_update_check(at_startup, outcome),
            UpdateMessage::Downloading(progress) => self.note_download_progress(progress),
            UpdateMessage::Downloaded(outcome) => self.note_download_finished(outcome),
            UpdateMessage::Installed(outcome) => self.note_install_finished(outcome),
        }
    }

    fn note_update_check(
        &mut self,
        at_startup: bool,
        outcome: Result<Option<UpdateOffer>, UpdateProblem>,
    ) {
        self.status = match outcome {
            Ok(None) => UpdateStatus::UpToDate,
            Ok(Some(offer)) => {
                self.notice_shown |= at_startup;
                UpdateStatus::Available(offer)
            }
            Err(problem) => {
                eprintln!("updates: check failed: {problem}");
                UpdateStatus::CheckFailed(problem.to_string())
            }
        };
    }

    fn note_download_progress(&mut self, latest: DownloadProgress) {
        if let UpdateStatus::Downloading { progress, .. } = &mut self.status {
            *progress = latest;
        }
    }

    fn note_download_finished(&mut self, outcome: Result<(), UpdateProblem>) {
        let Some(offer) = self.status.offer().cloned() else {
            return;
        };
        self.status = match outcome {
            Ok(()) => UpdateStatus::ReadyToRestart(offer),
            Err(problem) => failed_update(offer, &problem),
        };
    }

    fn note_install_finished(&mut self, outcome: Result<Installed, UpdateProblem>) {
        let Some(offer) = self.status.offer().cloned() else {
            return;
        };
        match outcome {
            Ok(Installed::DiskImageOpened { path }) => {
                self.status = UpdateStatus::DiskImageOpened { offer, path };
            }
            Ok(Installed::ReadyToStart(relaunch)) => {
                self.ready_to_start = Some(relaunch);
                self.status = UpdateStatus::Installed(offer);
            }
            Err(problem) => self.status = failed_update(offer, &problem),
        }
    }

    fn note_unstarted_update_work(&mut self, started: Result<(), std::io::Error>) {
        let Err(error) = started else {
            return;
        };
        let message = format!("can't start the update work: {error}");
        eprintln!("updates: {message}");
        self.status = match self.status.offer().cloned() {
            Some(offer) => UpdateStatus::Failed { offer, message },
            None => UpdateStatus::CheckFailed(message),
        };
    }

    fn idle_update_source(&self) -> Option<Arc<dyn UpdateSource>> {
        match self.status.is_busy() {
            true => None,
            false => self.source.clone(),
        }
    }

    pub(crate) fn put_off_the_update_notice(&mut self) {
        self.notice_shown = false;
    }
}

impl State {
    pub(crate) fn begin_updates(&mut self, source: Option<Arc<dyn UpdateSource>>) {
        let Some(source) = source else {
            return;
        };
        self.updates.use_source(source);
        match self.settings.updates.check_at_startup {
            None => self.ask_whether_to_check_at_startup(),
            Some(true) => self.updates.start_update_check(true),
            Some(false) => {}
        }
    }

    fn ask_whether_to_check_at_startup(&mut self) {
        if matches!(self.overlay.top, Overlay::None) {
            self.overlay.top = Overlay::UpdateQuestion;
        }
    }

    pub(crate) fn answer_update_question(&mut self, checks_at_startup: bool) {
        self.settings.updates.check_at_startup = Some(checks_at_startup);
        self.save_settings();
        self.close_overlay();
        if checks_at_startup {
            self.updates.start_update_check(true);
        }
    }

    pub(crate) fn toggle_update_checks_at_startup(&mut self) {
        let checks = self.settings.updates.check_at_startup == Some(true);
        self.settings.updates.check_at_startup = Some(!checks);
        self.save_settings();
    }

    pub(crate) fn restart_wait(&self) -> RestartWait {
        if !self.metadata.unsaved().is_empty() {
            return RestartWait::UnsavedMetadata;
        }
        let waits_for_ingest = !self.ingest.is_idle();
        let waits_for_uploads =
            self.uploads.unfinished_count() > 0 || self.uploads.preparations.is_preparing();
        let waits_for_work = self.batch_jobs.would_lose_work_when_stopped();
        match (waits_for_ingest, waits_for_uploads, waits_for_work) {
            (false, false, false) => RestartWait::Nothing,
            (true, false, false) => RestartWait::Ingest,
            (false, true, false) => RestartWait::Uploads,
            _ => RestartWait::RunningWork,
        }
    }

    pub(crate) fn restart_to_update(&mut self) {
        let UpdateStatus::ReadyToRestart(offer) = &self.updates.status else {
            return;
        };
        if self.restart_wait() != RestartWait::Nothing {
            return;
        }
        let offer = offer.clone();
        let Some(source) = self.updates.source.clone() else {
            return;
        };
        self.updates.status = UpdateStatus::Installing(offer);
        self.updates.ready_to_start = None;
        let post = self.updates.inbox.post();
        let started = spawn_update_work("install", move || {
            post.send(UpdateMessage::Installed(source.install()));
        });
        self.updates.note_unstarted_update_work(started);
    }

    pub(crate) fn apply_update_messages(&mut self, transaction: &mut Tx) -> bool {
        let messages = self.updates.inbox.take();
        let mut changed = !messages.is_empty();
        for message in messages {
            self.updates.apply_update_message(message);
        }
        if self.restart_wait() == RestartWait::Nothing
            && let Some(relaunch) = self.updates.ready_to_start.take()
        {
            self.start_the_installed_version(transaction, relaunch);
            changed = true;
        }
        changed
    }

    fn start_the_installed_version(&mut self, transaction: &mut Tx, relaunch: Relaunch) {
        let Some(offer) = self.updates.status.offer().cloned() else {
            return;
        };
        let Some(source) = self.updates.source.clone() else {
            return;
        };
        self.save_before_closing();
        if self.restart_wait() != RestartWait::Nothing {
            self.updates.ready_to_start = Some(relaunch);
            return;
        }
        match source.start_new_version(&relaunch) {
            Ok(()) => {
                self.close_overlay();
                transaction.close_window();
                self.updates.status = UpdateStatus::Installing(offer);
            }
            Err(problem) => self.updates.status = failed_update(offer, &problem),
        }
    }

    pub(crate) fn open_release_notes(&mut self) {
        let has_notes = (self.updates.status.offer()).is_some_and(|offer| !offer.notes.is_empty());
        if !has_notes || matches!(self.overlay.top, Overlay::ReleaseNotes) {
            return;
        }
        self.commit_open_field();
        self.overlay.open_over(Overlay::ReleaseNotes);
    }
}

fn failed_update(offer: UpdateOffer, problem: &UpdateProblem) -> UpdateStatus {
    eprintln!("updates: {problem}");
    UpdateStatus::Failed {
        offer,
        message: problem.to_string(),
    }
}

fn download_reporting_progress(
    source: &dyn UpdateSource,
    post: &Post<UpdateMessage>,
) -> Result<(), UpdateProblem> {
    let (progress, progress_reports) = mpsc::channel();
    let relay_post = post.clone();
    let relay = std::thread::spawn(move || {
        for report in progress_reports {
            relay_post.send(UpdateMessage::Downloading(report));
        }
    });
    let outcome = source.download(&progress);
    drop(progress);
    relay.join().ok();
    outcome
}

fn spawn_update_work(
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> Result<(), std::io::Error> {
    std::thread::Builder::new()
        .name(format!("update {name}"))
        .spawn(work)
        .map(drop)
}
