use std::path::PathBuf;

use rune::Waker;

use super::State;
use crate::config_files;
use crate::error::AppError;
use crate::inbox::Inbox;
use crate::latest_request_worker::LatestRequestWorker;
use crate::problem::Problem;
use crate::settings::Settings;

pub(crate) struct SettingsToWrite {
    pub(crate) destination: PathBuf,
    pub(crate) settings: Settings,
}

pub(crate) struct SettingsWriter {
    worker: LatestRequestWorker<SettingsToWrite>,
    failures: Inbox<AppError>,
}

impl SettingsWriter {
    pub(crate) fn new() -> Self {
        let failures = Inbox::default();
        let report_failure = failures.post();
        let worker = LatestRequestWorker::new("settings-write", move |request: SettingsToWrite| {
            if let Err(failure) =
                config_files::save_settings_to(&request.destination, &request.settings)
            {
                report_failure.send(failure);
            }
        });
        Self { worker, failures }
    }

    pub(crate) fn write_the_latest(&mut self, request: SettingsToWrite) -> std::io::Result<()> {
        self.worker.request(request)
    }

    pub(crate) fn wait_until_written(&self) {
        self.worker.wait_until_idle();
    }

    fn wake_through(&self, waker: Waker) {
        self.failures.wake_through(waker);
    }

    fn take_failures(&self) -> Vec<AppError> {
        self.failures.take()
    }
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        self.wait_until_written();
    }
}

impl State {
    pub(crate) fn save_settings(&mut self) {
        if let Some(reason) = self.config.settings_save_blocked_reason() {
            let reason = reason.to_owned();
            self.notices
                .show_failure(Problem::new("Settings not saved", reason));
            return;
        }
        let Some(destination) = self.config.writable_settings_path() else {
            return;
        };
        let request = SettingsToWrite {
            destination,
            settings: self.settings.clone(),
        };
        if let Err(source) = self.settings_writer.write_the_latest(request) {
            self.notices.report_problem(
                "Settings not saved",
                &AppError::SpawnWorkerThread { source },
            );
        }
    }

    pub(crate) fn wait_for_the_settings_to_be_written(&self) {
        self.settings_writer.wait_until_written();
    }

    pub(crate) fn apply_settings_write_failures(&mut self) -> bool {
        let failures = self.settings_writer.take_failures();
        let failed = !failures.is_empty();
        for failure in failures {
            self.notices.report_problem("Settings not saved", &failure);
        }
        failed
    }

    pub(crate) fn wake_settings_writes_through(&self, waker: Waker) {
        self.settings_writer.wake_through(waker);
    }
}
