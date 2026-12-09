use std::path::{Path, PathBuf};

use rune::{FileDialogError, Tx, Waker};

use super::running_scans::{Cancellation, RunningScans, SubfolderFinder};
use super::{DialogPlace, FolderRow, State, canonical, titled};
use crate::error::{AppError, describe};
use crate::folder_dialog::{
    FolderChoice, FolderDialogAnswer, FolderDialogBackend, FolderDialogError, MainWindow, TITLE,
    show_native_dialog,
};
use crate::folder_identity::ViewedFolders;
use crate::inbox::Inbox;
use crate::library;
use crate::problem::Problem;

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
                self.remember_where_the_folders_were_chosen(&choice);
                self.open_chosen_folders(&choice, transaction);
            }
            Ok(None) => {}
            Err(failure) => {
                eprintln!("folder dialog: {}", describe(&failure));
                self.ask_with_runes_folder_dialog(failure, transaction);
            }
        }
    }

    fn remember_where_the_folders_were_chosen(&mut self, choice: &FolderChoice) {
        if let Some(first) = choice.folders.first() {
            self.remember_dialog_place(DialogPlace::Folders, first);
        }
    }

    fn open_chosen_folders(&mut self, choice: &FolderChoice, transaction: &mut Tx) {
        let (openable, mut failures) = self.tell_openable_folders_from_failures(&choice.folders);
        match self.folder.shows_all {
            true => self.join_the_view_of_all_folders(&openable, transaction),
            false => failures.extend(self.list_the_rest_and_show_the_first(&openable, transaction)),
        }
        if choice.includes_subfolders {
            for folder in &openable {
                self.scan_subfolders_of(canonical(folder));
            }
        }
        self.report_failed_folders(&failures);
    }

    fn tell_openable_folders_from_failures<'chosen>(
        &self,
        chosen: &'chosen [PathBuf],
    ) -> (Vec<&'chosen Path>, Vec<AppError>) {
        let mut openable = Vec::new();
        let mut failures = Vec::new();
        for folder in chosen {
            match self.check_folder_can_be_opened(folder) {
                Ok(()) => openable.push(folder.as_path()),
                Err(failure) => failures.push(failure),
            }
        }
        (openable, failures)
    }

    fn check_folder_can_be_opened(&self, folder: &Path) -> Result<(), AppError> {
        match self.folder.shows_all && folder.is_dir() {
            true => Ok(()),
            false => library::check_folder_can_be_listed(folder),
        }
    }

    fn join_the_view_of_all_folders(&mut self, folders: &[&Path], transaction: &mut Tx) {
        if folders.is_empty() {
            return;
        }
        self.list_in_chosen_order(folders);
        self.save_settings();
        self.refresh_recent_folders();
        self.open_view(&ViewedFolders::All, transaction);
    }

    fn list_the_rest_and_show_the_first(
        &mut self,
        folders: &[&Path],
        transaction: &mut Tx,
    ) -> Vec<AppError> {
        let rest = folders.get(1..).unwrap_or_default();
        self.list_in_chosen_order(rest);
        let mut failures = Vec::new();
        for folder in folders {
            match self.try_open_folder(folder, transaction) {
                Ok(()) => return failures,
                Err(failure) => failures.push(failure),
            }
        }
        self.save_and_show_the_listed_folders(rest);
        failures
    }

    fn save_and_show_the_listed_folders(&mut self, listed: &[&Path]) {
        if listed.is_empty() {
            return;
        }
        self.save_settings();
        self.refresh_recent_folders();
    }

    fn list_in_chosen_order(&mut self, folders: &[&Path]) {
        for folder in folders.iter().rev() {
            self.settings.remember_folder(canonical(folder));
        }
    }

    fn report_failed_folders(&mut self, failures: &[AppError]) {
        match failures {
            [] => {}
            [only] => self.report_problem("Cannot open folder", only),
            several => {
                let reasons: Vec<String> =
                    several.iter().map(|failure| describe(failure)).collect();
                let summary = format!("Cannot open {} folders", several.len());
                self.show_failure(Problem::new(summary, reasons.join("\n")));
            }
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
