use std::path::{Path, PathBuf};

use rune::{FileDialogError, FileDialogOptions, Tx, Waker};

use super::subfolder_scan::folders_with_photos_below;
use super::{FolderRow, State};
use crate::error::describe;
use crate::folder_dialog::{
    FolderChoice, FolderDialogAnswer, FolderDialogBackend, FolderDialogError, MainWindow, TITLE,
    show_native_dialog,
};
use crate::inbox::Inbox;

const DIALOG_FAILED: &str = "Folder dialog failed";

enum FolderMessage {
    DialogClosed(FolderDialogAnswer),
    SubfoldersFound {
        parent: PathBuf,
        subfolders: Vec<FolderRow>,
    },
}

#[derive(Debug, thiserror::Error)]
#[error("{fallback}; before that, {first_failure}")]
struct NoDialogOpened {
    fallback: FileDialogError,
    first_failure: String,
}

#[derive(Default)]
pub(crate) struct FolderOpening {
    backend: FolderDialogBackend,
    main_window: MainWindow,
    inbox: Inbox<FolderMessage>,
    awaits_the_dialog: bool,
}

impl FolderOpening {
    pub(crate) fn through(backend: FolderDialogBackend, main_window: MainWindow) -> Self {
        Self {
            backend,
            main_window,
            ..Self::default()
        }
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    fn show_the_dialog_with_a_subfolders_box(&self) -> Result<(), FolderDialogError> {
        match self.backend {
            FolderDialogBackend::Scripted => Ok(()),
            FolderDialogBackend::Native => {
                let post = self.inbox.post();
                show_native_dialog(&self.main_window, move |answer| {
                    post.send(FolderMessage::DialogClosed(answer));
                })
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn is_awaiting_the_dialog(&self) -> bool {
        self.awaits_the_dialog
    }

    #[cfg(test)]
    pub(crate) fn answer_as_scripted(&self, answer: FolderDialogAnswer) -> bool {
        let is_waiting = self.backend == FolderDialogBackend::Scripted && self.awaits_the_dialog;
        if is_waiting {
            self.inbox.post().send(FolderMessage::DialogClosed(answer));
        }
        is_waiting
    }
}

impl State {
    pub(crate) fn choose_folder(&mut self, transaction: &mut Tx) {
        if self.folder_opening.awaits_the_dialog {
            return;
        }
        match self.folder_opening.show_the_dialog_with_a_subfolders_box() {
            Ok(()) => self.folder_opening.awaits_the_dialog = true,
            Err(failure) => ask_with_runes_folder_dialog(failure, transaction),
        }
    }

    pub(crate) fn apply_folder_messages(&mut self, transaction: &mut Tx) -> bool {
        let messages = self.folder_opening.inbox.take();
        let received_any = !messages.is_empty();
        for message in messages {
            match message {
                FolderMessage::DialogClosed(answer) => {
                    self.apply_folder_dialog_answer(answer, transaction);
                }
                FolderMessage::SubfoldersFound { parent, subfolders } => {
                    self.list_found_subfolders(&parent, subfolders);
                }
            }
        }
        received_any
    }

    pub(crate) fn list_found_subfolders(&mut self, parent: &Path, subfolders: Vec<FolderRow>) {
        if subfolders.is_empty() || !self.settings.lists_folder(parent) {
            return;
        }
        let found: Vec<PathBuf> = subfolders.iter().map(|row| row.path.clone()).collect();
        self.settings.remember_subfolders(parent, &found);
        self.save_settings();
        self.close_folder_menu();
        self.list_recent_folders_without_recounting(subfolders);
    }

    fn apply_folder_dialog_answer(&mut self, answer: FolderDialogAnswer, transaction: &mut Tx) {
        self.folder_opening.awaits_the_dialog = false;
        transaction.instant();
        match answer {
            Ok(Some(choice)) => self.open_chosen_folder(&choice, transaction),
            Ok(None) => {}
            Err(failure) => {
                eprintln!("folder dialog: {}", describe(&failure));
                ask_with_runes_folder_dialog(failure, transaction);
            }
        }
    }

    fn open_chosen_folder(&mut self, choice: &FolderChoice, transaction: &mut Tx) {
        match self.try_open_folder(&choice.folder, transaction) {
            Err(error) => self.report_problem("Cannot open folder", &error),
            Ok(()) if choice.includes_subfolders => self.scan_subfolders_of_the_open_folder(),
            Ok(()) => {}
        }
    }

    fn scan_subfolders_of_the_open_folder(&mut self) {
        let Some(parent) = self.folder.path.clone() else {
            return;
        };
        let post = self.folder_opening.inbox.post();
        let scan = std::thread::Builder::new()
            .name("subfolder-scan".into())
            .spawn(move || {
                let subfolders = folders_with_photos_below(&parent);
                post.send(FolderMessage::SubfoldersFound { parent, subfolders });
            });
        if let Err(error) = scan {
            self.report_problem("Cannot look for subfolders", &error);
        }
    }
}

fn ask_with_runes_folder_dialog(first_failure: FolderDialogError, transaction: &mut Tx) {
    let options = FileDialogOptions {
        title: TITLE.into(),
        ..FileDialogOptions::default()
    };
    transaction.open_folder(options, move |state: &mut State, chosen, transaction| {
        transaction.instant();
        match chosen {
            Ok(Some(path)) => state.open_folder(&path, transaction),
            Ok(None) => {}
            Err(fallback) => {
                let failure = NoDialogOpened {
                    fallback,
                    first_failure: describe(&first_failure),
                };
                state.report_problem(DIALOG_FAILED, &failure);
            }
        }
    });
}
