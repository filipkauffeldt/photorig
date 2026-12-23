use std::path::{Path, PathBuf};

use rune::{FileDialogOptions, Tx};
use serde::{Deserialize, Serialize};

use super::State;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DialogFolders {
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) folders: Option<PathBuf>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) setup_files: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogPlace {
    Folders,
    SetupFiles,
}

impl State {
    pub(crate) fn ask_for_folder(
        &self,
        place: DialogPlace,
        title: &str,
        transaction: &mut Tx,
        use_folder: impl FnOnce(&mut State, PathBuf, &mut Tx) + 'static,
    ) {
        let options = self.dialog_options(place, titled(title));
        transaction.open_folder(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(folder)) => {
                    state.remember_dialog_place(place, &folder);
                    use_folder(state, folder, transaction);
                }
                Ok(None) => {}
                Err(error) => state.notices.report_problem("Folder dialog failed", &error),
            }
        });
    }

    pub(crate) fn ask_for_file(
        &self,
        place: DialogPlace,
        options: FileDialogOptions,
        transaction: &mut Tx,
        use_file: impl FnOnce(&mut State, PathBuf, &mut Tx) + 'static,
    ) {
        let options = self.dialog_options(place, options);
        transaction.open_file(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(file)) => {
                    state.remember_dialog_place(place, &file);
                    use_file(state, file, transaction);
                }
                Ok(None) => {}
                Err(error) => state.notices.report_problem("File dialog failed", &error),
            }
        });
    }

    pub(crate) fn dialog_options(
        &self,
        place: DialogPlace,
        options: FileDialogOptions,
    ) -> FileDialogOptions {
        FileDialogOptions {
            directory: options
                .directory
                .or_else(|| self.remembered_dialog_folder(place)),
            ..options
        }
    }

    pub(crate) fn remembered_dialog_folder(&self, place: DialogPlace) -> Option<PathBuf> {
        let folders = &self.dialog_folders;
        let remembered = match place {
            DialogPlace::Folders => &folders.folders,
            DialogPlace::SetupFiles => &folders.setup_files,
        };
        remembered.clone().filter(|folder| folder.is_dir())
    }

    pub(crate) fn remember_dialog_place(&mut self, place: DialogPlace, chosen: &Path) {
        let Some(browsed) = chosen
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            return;
        };
        let folders = &mut self.dialog_folders;
        let remembered = match place {
            DialogPlace::Folders => &mut folders.folders,
            DialogPlace::SetupFiles => &mut folders.setup_files,
        };
        if remembered.as_deref() == Some(browsed) {
            return;
        }
        *remembered = Some(browsed.to_owned());
        self.save_dialog_folders();
    }
}

pub(crate) fn titled(title: &str) -> FileDialogOptions {
    FileDialogOptions {
        title: title.into(),
        ..FileDialogOptions::default()
    }
}
