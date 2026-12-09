use std::path::{Path, PathBuf};

use rune::{FileDialogError, Tx, Waker};

use super::running_scans::{Cancellation, RunningScans, SubfolderFinder};
use super::{DialogPlace, FolderRow, State, canonical, titled};
use crate::error::describe;
use crate::folder_dialog::{
    FolderDialogAnswer, FolderDialogBackend, FolderDialogError, MainWindow, TITLE,
    show_native_dialog,
};
use crate::inbox::Inbox;

const DIALOG_FAILED: &str = "Folder dialog failed";

enum FolderMessage {
    DialogClosed(FolderDialogAnswer),
    SubfoldersFound {
        parent: PathBuf,
        scan: Cancellation,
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
    scripted_start: Option<PathBuf>,
    find_subfolders: SubfolderFinder,
    pub(super) scans: RunningScans,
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

    fn show_the_dialog_with_a_subfolders_box(
        &mut self,
        start: Option<PathBuf>,
    ) -> Result<(), FolderDialogError> {
        match self.backend {
            FolderDialogBackend::Scripted => {
                self.scripted_start = start;
                Ok(())
            }
            FolderDialogBackend::Native => {
                let post = self.inbox.post();
                show_native_dialog(&self.main_window, start, move |answer| {
                    post.send(FolderMessage::DialogClosed(answer));
                })
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn find_subfolders_with(
        &mut self,
        find: impl Fn(&Path, &Cancellation) -> Option<Vec<FolderRow>> + Send + Sync + 'static,
    ) {
        self.find_subfolders = SubfolderFinder::new(find);
    }

    #[cfg(test)]
    pub(crate) fn scripted_dialog_start(&self) -> Option<&Path> {
        self.scripted_start.as_deref()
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
        let start = self.remembered_dialog_folder(DialogPlace::Folders);
        match self
            .folder_opening
            .show_the_dialog_with_a_subfolders_box(start)
        {
            Ok(()) => self.folder_opening.awaits_the_dialog = true,
            Err(failure) => self.ask_with_runes_folder_dialog(failure, transaction),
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
                FolderMessage::SubfoldersFound {
                    parent,
                    scan,
                    subfolders,
                } => self.finish_subfolder_scan(&parent, &scan, subfolders, transaction),
            }
        }
        received_any
    }

    fn finish_subfolder_scan(
        &mut self,
        parent: &Path,
        scan: &Cancellation,
        subfolders: Vec<FolderRow>,
        transaction: &mut Tx,
    ) {
        if scan.is_cancelled() {
            return;
        }
        self.folder_opening.scans.forget(scan);
        let found_any = !subfolders.is_empty();
        self.list_found_subfolders(parent, subfolders);
        if found_any && self.folder.shows_all {
            self.view_all_folders(transaction);
        }
    }

    fn list_found_subfolders(&mut self, parent: &Path, subfolders: Vec<FolderRow>) {
        if subfolders.is_empty() {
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
            Ok(Some(choice)) => {
                if let Some(first) = choice.folders.first() {
                    self.remember_dialog_place(DialogPlace::Folders, first);
                    self.open_chosen_folder(first, choice.includes_subfolders, transaction);
                }
            }
            Ok(None) => {}
            Err(failure) => {
                eprintln!("folder dialog: {}", describe(&failure));
                self.ask_with_runes_folder_dialog(failure, transaction);
            }
        }
    }

    fn open_chosen_folder(
        &mut self,
        folder: &Path,
        includes_subfolders: bool,
        transaction: &mut Tx,
    ) {
        let opened = match self.folder.shows_all {
            true => {
                self.open_folder(folder, transaction);
                Ok(())
            }
            false => self.try_open_folder(folder, transaction),
        };
        match opened {
            Err(error) => self.report_problem("Cannot open folder", &error),
            Ok(()) if includes_subfolders => self.scan_subfolders_of(canonical(folder)),
            Ok(()) => {}
        }
    }

    fn scan_subfolders_of(&mut self, parent: PathBuf) {
        if let Err(error) = self.spawn_subfolder_scan(parent) {
            self.report_problem("Cannot look for subfolders", &error);
        }
    }

    fn spawn_subfolder_scan(&mut self, parent: PathBuf) -> std::io::Result<()> {
        let post = self.folder_opening.inbox.post();
        let finder = self.folder_opening.find_subfolders.clone();
        let scan = self.folder_opening.scans.start(&parent);
        let started_scan = scan.clone();
        let spawned = std::thread::Builder::new()
            .name("subfolder-scan".into())
            .spawn(move || {
                if let Some(subfolders) = finder.find(&parent, &scan) {
                    post.send(FolderMessage::SubfoldersFound {
                        parent,
                        scan,
                        subfolders,
                    });
                }
            });
        if spawned.is_err() {
            self.folder_opening.scans.forget(&started_scan);
        }
        spawned.map(drop)
    }
}

impl State {
    fn ask_with_runes_folder_dialog(&self, first_failure: FolderDialogError, transaction: &mut Tx) {
        let options = self.dialog_options(DialogPlace::Folders, titled(TITLE));
        transaction.open_folder(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(path)) => {
                    state.remember_dialog_place(DialogPlace::Folders, &path);
                    state.open_folder(&path, transaction);
                }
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
}
