use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;

use rune::Tx;

use super::{Folder, Reach, State};
use crate::error::{AppError, describe};
use crate::folder_history::FolderHistory;
use crate::folder_identity::{ViewedFolders, same_folder};
use crate::inbox::Inbox;
use crate::latest_request_worker::LatestRequestWorker;
use crate::library::{self, Item};

#[derive(Clone)]
pub(super) enum ListingTarget {
    Folder {
        path: PathBuf,
        missing: Vec<PathBuf>,
    },
    Several(Folder),
}

impl ListingTarget {
    fn involves(&self, closed: &[PathBuf]) -> bool {
        let listed: Vec<&PathBuf> = match self {
            ListingTarget::Folder { path, .. } => vec![path],
            ListingTarget::Several(folder) => folder.members.iter().collect(),
        };
        let is_closed = |member: &PathBuf| closed.iter().any(|gone| same_folder(gone, member));
        listed.into_iter().any(is_closed)
    }
}

pub(super) struct RecencyToKeep {
    folders: Vec<PathBuf>,
    views: Vec<ViewedFolders>,
}

impl RecencyToKeep {
    pub(super) fn of(history: &FolderHistory) -> Self {
        Self {
            folders: history.folders_by_recency.clone(),
            views: history.views_by_recency.clone(),
        }
    }

    fn restore(self, history: &mut FolderHistory) {
        history.folders_by_recency = self.folders;
        history.views_by_recency = self.views;
    }
}

struct ListedFolder {
    items: Arc<[Item]>,
    folder: Folder,
}

struct ListingRequest {
    token: u64,
    target: ListingTarget,
}

struct Listing {
    token: u64,
    listed: Result<ListedFolder, AppError>,
}

pub(super) struct AwaitedListing {
    token: u64,
    target: ListingTarget,
    recency: Option<RecencyToKeep>,
    failures: Vec<AppError>,
    replaces_gone_folders: bool,
}

pub(crate) struct FolderListing {
    worker: LatestRequestWorker<ListingRequest>,
    inbox: Inbox<Listing>,
    started: u64,
    awaited: Option<AwaitedListing>,
    recency_to_keep: Option<RecencyToKeep>,
}

impl FolderListing {
    pub(crate) fn new() -> Self {
        let inbox = Inbox::default();
        let post = inbox.post();
        let worker = LatestRequestWorker::new("folder-listing", move |request: ListingRequest| {
            post.send(Listing {
                token: request.token,
                listed: list_the_target(request.target),
            });
        });
        Self {
            worker,
            inbox,
            started: 0,
            awaited: None,
            recency_to_keep: None,
        }
    }

    pub(crate) fn wake_through(&self, waker: rune::Waker) {
        self.inbox.wake_through(waker);
    }

    pub(super) fn keep_the_recency_of_the_next_listing(&mut self, recency: RecencyToKeep) {
        self.recency_to_keep = Some(recency);
    }

    pub(super) fn take_the_recency_to_keep(&mut self) -> Option<RecencyToKeep> {
        self.recency_to_keep.take()
    }

    pub(super) fn stop_awaiting(&mut self) -> Option<AwaitedListing> {
        self.awaited.take()
    }

    pub(super) fn hold_failures_until_listed(&mut self, failures: Vec<AppError>) -> Vec<AppError> {
        match &mut self.awaited {
            Some(awaited) => {
                awaited.failures.extend(failures);
                Vec::new()
            }
            None => failures,
        }
    }

    pub(super) fn awaits_a_wanted_view(&self) -> bool {
        (self.awaited.as_ref()).is_some_and(|awaited| !awaited.replaces_gone_folders)
    }

    pub(super) fn mark_the_awaited_as_a_replacement(&mut self) {
        if let Some(awaited) = &mut self.awaited {
            awaited.replaces_gone_folders = true;
        }
    }

    pub(super) fn stop_awaiting_listings_that_involve(&mut self, closed: &[PathBuf]) -> bool {
        let involved =
            (self.awaited.as_ref()).is_some_and(|awaited| awaited.target.involves(closed));
        if involved {
            self.awaited = None;
        }
        involved
    }

    fn begin(&mut self, target: ListingTarget, recency: Option<RecencyToKeep>) -> ListingRequest {
        self.started += 1;
        let token = self.started;
        let failures = (self.awaited.take()).map_or_else(Vec::new, |replaced| replaced.failures);
        self.awaited = Some(AwaitedListing {
            token,
            target: target.clone(),
            recency,
            failures,
            replaces_gone_folders: false,
        });
        ListingRequest { token, target }
    }

    fn finish(&mut self, token: u64) -> Option<AwaitedListing> {
        self.awaited.take_if(|awaited| awaited.token == token)
    }

    #[cfg(test)]
    pub(crate) fn is_listing(&self) -> bool {
        self.awaited.is_some()
    }
}

fn list_the_target(target: ListingTarget) -> Result<ListedFolder, AppError> {
    let mut folder = match target {
        ListingTarget::Folder { path, missing } => Folder::at(&path).missing_from_it(missing),
        ListingTarget::Several(folder) => folder,
    };
    let listing = library::items_in_folders(&folder.members)?;
    folder.files_not_shown = listing.files_not_shown;
    Ok(ListedFolder {
        items: listing.items.into(),
        folder,
    })
}

impl State {
    pub(super) fn show_listing_of(
        &mut self,
        target: ListingTarget,
        transaction: &mut Tx,
    ) -> Result<(), AppError> {
        let recency = self.folder_listing.take_the_recency_to_keep();
        if self.loader.decodes_inline() {
            let listed = list_the_target(target)?;
            self.show_listed(listed, recency, transaction);
            return Ok(());
        }
        self.start_listing_in_background(target, recency, transaction)
    }

    pub(crate) fn apply_folder_listings(&mut self, transaction: &mut Tx) -> bool {
        let listings = self.folder_listing.inbox.take();
        let received_any = !listings.is_empty();
        for listing in listings {
            if let Some(awaited) = self.folder_listing.finish(listing.token) {
                self.show_the_listing(listing.listed, awaited, transaction);
            }
        }
        received_any
    }

    pub(crate) fn finish_listing_folders(&mut self, transaction: &mut Tx) {
        self.folder_listing.worker.wait_until_idle();
        self.apply_folder_listings(transaction);
    }

    pub(super) fn restore_the_recency_nobody_listed_for(&mut self) {
        if let Some(recency) = self.folder_listing.take_the_recency_to_keep() {
            recency.restore(&mut self.folder_list.history);
            self.save_folder_history();
        }
    }

    fn start_listing_in_background(
        &mut self,
        target: ListingTarget,
        recency: Option<RecencyToKeep>,
        transaction: &mut Tx,
    ) -> Result<(), AppError> {
        let request = self.folder_listing.begin(target, recency);
        let Err(source) = self.folder_listing.worker.request(request) else {
            return Ok(());
        };
        eprintln!("{}", describe(&AppError::SpawnWorkerThread { source }));
        let Some(unstarted) = self.folder_listing.stop_awaiting() else {
            return Ok(());
        };
        let listed = list_the_target(unstarted.target)?;
        self.show_listed(listed, unstarted.recency, transaction);
        Ok(())
    }

    pub(super) fn report_failed_folders_once_listed(&mut self, failures: Vec<AppError>) {
        let unheld = self.folder_listing.hold_failures_until_listed(failures);
        self.report_failed_folders(&unheld);
    }

    fn show_the_listing(
        &mut self,
        listed: Result<ListedFolder, AppError>,
        awaited: AwaitedListing,
        transaction: &mut Tx,
    ) {
        let mut failures = awaited.failures;
        match listed {
            Ok(listed) => self.show_listed(listed, awaited.recency, transaction),
            Err(error) => {
                self.note_the_folder_that_could_not_be_listed(&error);
                failures.push(error);
                self.save_folder_history();
                self.refresh_recent_folders();
                // A replacement that fails is not replaced again, which could go on for ever.
                if !awaited.replaces_gone_folders {
                    self.leave_the_shown_view_if_any_of_it_is_gone(transaction);
                }
            }
        }
        self.report_failed_folders(&failures);
    }

    // From the error alone: a stat on a drive that just went can hang the window.
    fn note_the_folder_that_could_not_be_listed(&mut self, error: &AppError) {
        let AppError::ListFolder { path, source } = error else {
            return;
        };
        let reach = match source.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => Reach::NotConnected,
            _ => Reach::Unreadable,
        };
        self.folder_list.note_reach_of(path, reach);
    }

    fn show_listed(
        &mut self,
        listed: ListedFolder,
        recency: Option<RecencyToKeep>,
        transaction: &mut Tx,
    ) {
        let ListedFolder { items, folder } = listed;
        self.show_photos(&items, folder, transaction);
        if let Some(recency) = recency {
            recency.restore(&mut self.folder_list.history);
            self.save_folder_history();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::state::reading_without_blocking_tests::state_over;

    fn folder_holding(names: &[&str]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for name in names {
            std::fs::write(folder.path().join(name), b"jpeg").unwrap();
        }
        folder
    }

    fn names_shown(state: &State) -> Vec<String> {
        (0..state.photos.image_count())
            .map(|index| state.photos.image_name(index))
            .collect()
    }

    fn shown_folder(state: &State) -> Option<PathBuf> {
        state.folder.path.clone()
    }

    fn canonical_of(folder: &Path) -> PathBuf {
        crate::state::canonical(folder)
    }

    #[test]
    fn a_folder_opened_with_a_background_loader_shows_once_its_listing_arrives() {
        let first = folder_holding(&["a.jpg"]);
        let second = folder_holding(&["b.jpg", "c.jpg"]);
        let mut state = state_over(first.path(), false);

        state.view_only(second.path(), &mut Tx::default());

        assert!(state.folder_listing.is_listing());
        assert_eq!(shown_folder(&state), Some(canonical_of(first.path())));
        assert_eq!(names_shown(&state), ["a.jpg"]);
        state.finish_listing_folders(&mut Tx::default());
        assert!(!state.folder_listing.is_listing());
        assert_eq!(shown_folder(&state), Some(canonical_of(second.path())));
        assert_eq!(names_shown(&state), ["b.jpg", "c.jpg"]);
    }

    #[test]
    fn an_inline_loader_lists_the_folder_before_the_call_returns() {
        let first = folder_holding(&["a.jpg"]);
        let second = folder_holding(&["b.jpg"]);
        let mut state = state_over(first.path(), true);

        state.view_only(second.path(), &mut Tx::default());

        assert!(!state.folder_listing.is_listing());
        assert_eq!(names_shown(&state), ["b.jpg"]);
    }

    #[test]
    fn a_listing_replaced_by_a_later_one_is_never_shown() {
        let first = folder_holding(&["a.jpg"]);
        let skipped = folder_holding(&["skipped.jpg", "one.MOV", "two.MOV", "three.MOV"]);
        let wanted = folder_holding(&["wanted.jpg", "one.WEBP"]);
        let mut state = state_over(first.path(), false);

        state.view_only(skipped.path(), &mut Tx::default());
        state.view_only(wanted.path(), &mut Tx::default());
        state.finish_listing_folders(&mut Tx::default());

        assert_eq!(shown_folder(&state), Some(canonical_of(wanted.path())));
        assert_eq!(names_shown(&state), ["wanted.jpg"]);
        assert_eq!(state.folder.files_not_shown.total(), 1);
        assert!(!state.folder_list.history.lists_folder(skipped.path()));
    }

    #[test]
    fn closing_the_folder_being_listed_drops_its_listing() {
        let first = folder_holding(&["a.jpg"]);
        let second = folder_holding(&["b.jpg"]);
        let mut state = state_over(first.path(), false);
        state.view_only(second.path(), &mut Tx::default());

        state.close_folder(second.path(), &mut Tx::default());
        state.finish_listing_folders(&mut Tx::default());

        assert_eq!(shown_folder(&state), Some(canonical_of(first.path())));
        assert!(!state.folder_list.history.lists_folder(second.path()));
    }

    #[test]
    fn showing_a_folder_at_once_drops_the_listing_still_in_flight() {
        let first = folder_holding(&["a.jpg", "scan.BMP"]);
        let slow = folder_holding(&["slow.jpg", "slow.WEBP"]);
        let mut state = state_over(first.path(), false);
        state.view_only(slow.path(), &mut Tx::default());

        state.show_empty_library(&mut Tx::default());
        assert_eq!(state.folder.files_not_shown.total(), 0);
        state.finish_listing_folders(&mut Tx::default());

        assert_eq!(shown_folder(&state), None);
        assert!(names_shown(&state).is_empty());
        assert_eq!(state.folder.files_not_shown.total(), 0);
    }

    #[test]
    fn failures_held_for_a_listing_are_reported_after_the_folder_shows() {
        let first = folder_holding(&["a.jpg"]);
        let second = folder_holding(&["b.jpg"]);
        let mut state = state_over(first.path(), false);
        state.view_only(second.path(), &mut Tx::default());
        let failure = AppError::ListFolder {
            path: PathBuf::from("/gone"),
            source: std::io::Error::from(std::io::ErrorKind::NotFound),
        };

        state.report_failed_folders_once_listed(vec![failure]);
        assert!(state.notices.toast().is_none());
        state.finish_listing_folders(&mut Tx::default());

        assert_eq!(names_shown(&state), ["b.jpg"]);
        assert_eq!(state.notices.toast().unwrap().message, "Cannot open folder");
    }

    #[test]
    fn a_folder_that_cannot_be_listed_is_reported_and_leaves_the_open_folder_shown() {
        let first = folder_holding(&["a.jpg", "scan.BMP"]);
        let gone = first.path().join("gone");
        let mut state = state_over(first.path(), false);

        state.view_only(&gone, &mut Tx::default());
        state.finish_listing_folders(&mut Tx::default());

        let toast = state.notices.toast().expect("the failure is reported");
        assert_eq!(toast.message, "Cannot open folder");
        assert_eq!(shown_folder(&state), Some(canonical_of(first.path())));
        assert_eq!(names_shown(&state), ["a.jpg"]);
        assert_eq!(state.folder.files_not_shown.total(), 1);
    }
}
