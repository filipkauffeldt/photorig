use std::path::{Path, PathBuf};

use rune::{FileDialogChoice, FileDialogChoiceResult, FileDialogRequest, Tx, Waker};

use super::super::running_scans::{Cancellation, RunningScans, SubfolderFinder};
use super::super::{DialogPlace, State, canonical, titled};
use super::{FolderList, FolderRow};
use crate::error::{AppError, describe};
use crate::folder_identity::ViewedFolders;
use crate::inbox::Inbox;
use crate::library;
use crate::problem::Problem;

const SUBFOLDERS_CHECKBOX: &str = "subfolders";

pub(in crate::state) struct FoundSubfolders {
    parent: PathBuf,
    scan: Cancellation,
    subfolders: Vec<FolderRow>,
}

#[derive(Default)]
pub(super) struct FolderOpening {
    inbox: Inbox<FoundSubfolders>,
    awaits_the_dialog: bool,
    find_subfolders: SubfolderFinder,
    scans: RunningScans,
}

impl FolderOpening {
    pub(super) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    #[cfg(test)]
    fn find_subfolders_with(
        &mut self,
        find: impl Fn(&Path, &Cancellation) -> Option<Vec<FolderRow>> + Send + Sync + 'static,
    ) {
        self.find_subfolders = SubfolderFinder::new(find);
    }
}

impl FolderList {
    pub(in crate::state) fn begin_choosing_folders(&mut self) -> bool {
        if self.opening.awaits_the_dialog {
            return false;
        }
        self.opening.awaits_the_dialog = true;
        true
    }

    pub(in crate::state) fn folder_dialog_closed(&mut self) {
        self.opening.awaits_the_dialog = false;
    }

    pub(in crate::state) fn take_found_subfolders(&mut self) -> Vec<FoundSubfolders> {
        self.opening.inbox.take()
    }

    pub(in crate::state) fn end_subfolder_scan(&mut self, scan: &Cancellation) {
        self.opening.scans.forget(scan);
    }

    pub(crate) fn is_scanning_subfolders_of(&self, folder: &Path) -> bool {
        self.opening.scans.include(folder)
    }

    pub(crate) fn cancel_scans_of_unlisted_folders(&mut self) {
        let history = &self.history;
        (self.opening.scans).keep_only(|parent| history.lists_folder(parent));
    }

    pub(crate) fn start_subfolder_scan(&mut self, parent: PathBuf) -> std::io::Result<()> {
        let post = self.opening.inbox.post();
        let finder = self.opening.find_subfolders.clone();
        let scan = self.opening.scans.start(&parent);
        let started_scan = scan.clone();
        let spawned = std::thread::Builder::new()
            .name("subfolder-scan".into())
            .spawn(move || {
                if let Some(subfolders) = finder.find(&parent, &scan) {
                    post.send(FoundSubfolders {
                        parent,
                        scan,
                        subfolders,
                    });
                }
            });
        if spawned.is_err() {
            self.opening.scans.forget(&started_scan);
        }
        spawned.map(drop)
    }

    #[cfg(test)]
    pub(crate) fn stage_subfolder_finder(
        &mut self,
        find: impl Fn(&Path, &Cancellation) -> Option<Vec<FolderRow>> + Send + Sync + 'static,
    ) {
        self.opening.find_subfolders_with(find);
    }
}

impl State {
    pub(crate) fn choose_folder(&mut self, transaction: &mut Tx) {
        if !self.folder_list.begin_choosing_folders() {
            return;
        }
        let options = self.dialog_options(DialogPlace::Folders, titled("Open folder"));
        let request = FileDialogRequest::open_folders(options).checkbox(
            SUBFOLDERS_CHECKBOX,
            "Include subfolders",
            false,
        );
        transaction.show_file_dialog(request, State::apply_folder_dialog_answer);
    }

    pub(crate) fn apply_found_subfolders(&mut self, transaction: &mut Tx) -> bool {
        let messages = self.folder_list.take_found_subfolders();
        let received_any = !messages.is_empty();
        for found in messages {
            self.finish_subfolder_scan(&found.parent, &found.scan, found.subfolders, transaction);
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
        self.folder_list.end_subfolder_scan(scan);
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
        self.folder_list.history.remember_subfolders(parent, &found);
        self.save_folder_history();
        self.menus.close_folder_menu();
        self.folder_list
            .list_recent_folders_without_recounting(subfolders);
    }

    fn apply_folder_dialog_answer(&mut self, answer: FileDialogChoiceResult, transaction: &mut Tx) {
        self.folder_list.folder_dialog_closed();
        transaction.instant();
        match answer {
            Ok(Some(choice)) => {
                self.remember_where_the_folders_were_chosen(&choice);
                self.open_chosen_folders(&choice, transaction);
            }
            Ok(None) => {}
            Err(error) => self.notices.report_problem("Folder dialog failed", &error),
        }
    }

    fn remember_where_the_folders_were_chosen(&mut self, choice: &FileDialogChoice) {
        if let Some(first) = choice.paths.first() {
            self.remember_dialog_place(DialogPlace::Folders, first);
        }
    }

    fn open_chosen_folders(&mut self, choice: &FileDialogChoice, transaction: &mut Tx) {
        let (openable, mut failures) = self.tell_openable_folders_from_failures(&choice.paths);
        match self.folder.shows_all {
            true => self.join_the_view_of_all_folders(&openable, transaction),
            false => failures.extend(self.list_the_rest_and_show_the_first(&openable, transaction)),
        }
        if choice.is_checked(SUBFOLDERS_CHECKBOX) {
            for folder in &openable {
                self.scan_subfolders_of(canonical(folder));
            }
        }
        self.report_failed_folders_once_listed(failures);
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
        self.save_folder_history();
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
                Ok(()) => {
                    self.folder_list.stop_waiting_for_its_drive();
                    return failures;
                }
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
        self.save_folder_history();
        self.refresh_recent_folders();
    }

    fn list_in_chosen_order(&mut self, folders: &[&Path]) {
        for folder in folders.iter().rev() {
            self.folder_list.history.remember_folder(canonical(folder));
        }
    }

    pub(in crate::state) fn report_failed_folders(&mut self, failures: &[AppError]) {
        match failures {
            [] => {}
            [only] => self.notices.report_problem("Cannot open folder", only),
            several => {
                let reasons: Vec<String> =
                    several.iter().map(|failure| describe(failure)).collect();
                let summary = format!("Cannot open {} folders", several.len());
                self.notices
                    .show_failure(Problem::new(summary, reasons.join("\n")));
            }
        }
    }

    fn scan_subfolders_of(&mut self, parent: PathBuf) {
        if let Err(error) = self.folder_list.start_subfolder_scan(parent) {
            self.notices
                .report_problem("Cannot look for subfolders", &error);
        }
    }
}
