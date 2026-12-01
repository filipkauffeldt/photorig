use std::path::PathBuf;

use rune::Tx;

use super::State;
use crate::external_editor::{Launch, plan_launch, start_program};
use crate::facts::is_jpeg;
use crate::settings::PairFile;

impl State {
    pub(crate) fn open_in_editor(&mut self, transaction: &mut Tx) {
        let files = self.files_to_open();
        match plan_launch(&self.settings.editor, &files) {
            Launch::SystemOpener(files) => self.open_with_system(&files, transaction),
            Launch::Program { program, arguments } => {
                if let Err(error) = start_program(&program, &arguments) {
                    self.report_problem("Cannot start editor", &error);
                }
            }
        }
    }

    pub(crate) fn reveal_folder(&mut self, transaction: &mut Tx) {
        let Some(folder) = self.folder.path.clone() else {
            return;
        };
        if let Err(error) = transaction.open_path(&folder) {
            self.report_problem("Cannot show folder", &error);
        }
    }

    fn files_to_open(&self) -> Vec<PathBuf> {
        let wants_jpeg = self.settings.editor.send == PairFile::Jpeg;
        self.action_targets()
            .into_iter()
            .map(|index| {
                let record = &self.records[index];
                match &record.companion {
                    Some(companion) if wants_jpeg == is_jpeg(companion) => companion.clone(),
                    _ => record.path.clone(),
                }
            })
            .collect()
    }

    fn open_with_system(&mut self, files: &[PathBuf], transaction: &mut Tx) {
        for file in files {
            if let Err(error) = transaction.open_path(file) {
                self.report_problem("Cannot open file", &error);
            }
        }
    }
}
