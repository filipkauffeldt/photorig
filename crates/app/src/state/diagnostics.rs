use rune::Tx;

use super::State;
use crate::crash_log::{self, CrashLog};
use crate::diagnostics::{self, Diagnostics, OpenFolder};
use crate::{build_info, operating_system};

const COPIED_NOTICE: &str = "Copied diagnostics";

impl State {
    pub(crate) fn announce_the_crash_from_the_last_run(&mut self) {
        if !self.config.writable {
            return;
        }
        let Some(folder) = self.config.crash_logs.clone() else {
            return;
        };
        let Some(crash) = crash_log::unannounced_crash_log(&folder) else {
            return;
        };
        self.notices.show_unannounced_crash(crash.text.clone());
        self.mark_announced(&folder, &crash);
    }

    fn mark_announced(&mut self, folder: &std::path::Path, crash: &CrashLog) {
        if let Err(failure) = crash_log::mark_announced(folder, crash) {
            eprintln!("crash log: cannot record that it was announced: {failure}");
        }
    }

    pub(crate) fn copy_diagnostics(&mut self, transaction: &mut Tx) {
        transaction.copy(self.diagnostics_text());
        self.notices.show_notice(COPIED_NOTICE.to_owned());
    }

    pub(crate) fn diagnostics_text(&self) -> String {
        diagnostics::render(&self.collect_diagnostics(), &self.words_to_keep_private())
    }

    fn collect_diagnostics(&self) -> Diagnostics {
        Diagnostics {
            version: build_info::VERSION.to_owned(),
            commit: build_info::COMMIT.to_owned(),
            operating_system: operating_system::description().to_owned(),
            architecture: std::env::consts::ARCH.to_owned(),
            window_size: self.window.window_size(),
            display_scale: self.window.display_scale(),
            open_folder: self.open_folder_for_diagnostics(),
            folders_in_list: self.folder_list.listed_folder_count(),
            running_ingests: self
                .ingest
                .runs
                .iter()
                .filter(|run| run.is_copying())
                .count(),
            running_uploads: self.uploads.unfinished_count(),
            recent_problems: self.notices.recent_problems(),
            crash_log: self.newest_crash_log_text(),
        }
    }

    fn open_folder_for_diagnostics(&self) -> Option<OpenFolder> {
        let shown = match &self.folder.path {
            Some(path) => photorig_core::path::display_path(path),
            None => self.folder.name.clone(),
        };
        (!shown.is_empty()).then(|| OpenFolder {
            path: shown,
            photos: self.photos.photo_count(),
            noun: self.photos.counts().noun(),
        })
    }

    fn newest_crash_log_text(&self) -> Option<String> {
        let folder = self.config.crash_logs.as_deref()?;
        Some(crash_log::newest_crash_log(folder)?.text)
    }

    fn words_to_keep_private(&self) -> Vec<String> {
        self.uploads_ui
            .presets()
            .presets
            .iter()
            .map(|preset| preset.user.clone())
            .chain(self.uploads.user_names())
            .collect()
    }
}
