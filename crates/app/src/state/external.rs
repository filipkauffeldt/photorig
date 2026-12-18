use std::collections::BTreeSet;
use std::path::PathBuf;

use rune::{OpenPathError, OpenWithRequest, Tx};

use super::State;
use crate::external_editor::{Launch, plan_launch};
use crate::facts::is_jpeg;
use crate::file_ops::file_set_of;
use crate::settings::PairFile;

impl State {
    pub(crate) fn open_in_editor(&mut self, transaction: &mut Tx) {
        let files = self.files_to_open();
        if files.is_empty() {
            return;
        }
        match plan_launch(&self.settings.editor, &files) {
            Launch::SystemOpener(files) => self.open_with_system(&files, transaction),
            Launch::Application(request) => self.launch_editor(request, transaction),
        }
    }

    pub(crate) fn open_selection_with_default_app(&mut self, transaction: &mut Tx) {
        let files: Vec<PathBuf> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index))
            .map(|record| record.path.clone())
            .collect();
        self.open_with_system(&files, transaction);
    }

    pub(crate) fn reveal_selected_in_file_manager(&mut self, transaction: &mut Tx) {
        let folders: BTreeSet<PathBuf> = self
            .browsing
            .action_targets()
            .into_iter()
            .filter_map(|index| self.photos.record(index))
            .flat_map(file_set_of)
            .filter_map(|path| path.parent().map(PathBuf::from))
            .collect();
        for folder in folders {
            if let Err(error) = transaction.open_path(&folder) {
                self.notices.report_problem("Cannot show folder", &error);
            }
        }
    }

    pub(crate) fn copy_selected_paths(&mut self, transaction: &mut Tx) {
        let targets = self.browsing.action_targets();
        let text = targets
            .iter()
            .filter_map(|&index| self.photos.record(index))
            .map(|record| record.path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            return;
        }
        transaction.copy(text);
        let message = match targets.len() {
            1 => "Copied path".to_owned(),
            _ => format!("Copied {} paths", targets.len()),
        };
        self.notices.show_notice(message);
    }

    pub(crate) fn reveal_folder(&mut self, transaction: &mut Tx) {
        let Some(folder) = self.folder.path.clone() else {
            return;
        };
        if let Err(error) = transaction.open_path(&folder) {
            self.notices.report_problem("Cannot show folder", &error);
        }
    }

    fn files_to_open(&self) -> Vec<PathBuf> {
        let wants_jpeg = self.settings.editor.send == PairFile::Jpeg;
        self.browsing
            .action_targets()
            .into_iter()
            .map(|index| {
                let record = &self.photos.records()[index];
                match &record.companion {
                    Some(companion) if wants_jpeg == is_jpeg(companion) => companion.clone(),
                    _ => record.path.clone(),
                }
            })
            .collect()
    }

    fn launch_editor(&mut self, request: OpenWithRequest, transaction: &mut Tx) {
        let queued = transaction.open_with(request, |state: &mut State, outcome, _: &mut Tx| {
            if let Err(error) = outcome {
                state.report_editor_not_started(&error);
            }
        });
        if let Err(error) = queued {
            self.report_editor_not_started(&error);
        }
    }

    fn report_editor_not_started(&mut self, error: &OpenPathError) {
        self.notices.report_problem("Cannot start editor", error);
    }

    fn open_with_system(&mut self, files: &[PathBuf], transaction: &mut Tx) {
        for file in files {
            if let Err(error) = transaction.open_path(file) {
                self.notices.report_problem("Cannot open file", &error);
            }
        }
    }
}
