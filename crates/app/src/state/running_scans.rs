use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::subfolder_scan::folders_with_photos_below;
use super::{FolderRow, State};
use crate::folder_identity::same_folder;

#[derive(Debug, Clone, Default)]
pub(crate) struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn is_the_same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

type Find = dyn Fn(&Path, &Cancellation) -> Option<Vec<FolderRow>> + Send + Sync;

#[derive(Clone)]
pub(super) struct SubfolderFinder(Arc<Find>);

impl Default for SubfolderFinder {
    fn default() -> Self {
        Self(Arc::new(|parent, cancellation| {
            folders_with_photos_below(parent, || cancellation.is_cancelled())
        }))
    }
}

impl SubfolderFinder {
    #[cfg(test)]
    pub(super) fn new(
        find: impl Fn(&Path, &Cancellation) -> Option<Vec<FolderRow>> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(find))
    }

    pub(super) fn find(
        &self,
        parent: &Path,
        cancellation: &Cancellation,
    ) -> Option<Vec<FolderRow>> {
        (self.0)(parent, cancellation)
    }
}

struct RunningScan {
    parent: PathBuf,
    cancellation: Cancellation,
}

impl Drop for RunningScan {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

#[derive(Default)]
pub(super) struct RunningScans(Vec<RunningScan>);

impl RunningScans {
    pub(super) fn start(&mut self, parent: &Path) -> Cancellation {
        self.keep_only(|scanned| !same_folder(scanned, parent));
        let cancellation = Cancellation::default();
        self.0.push(RunningScan {
            parent: parent.to_owned(),
            cancellation: cancellation.clone(),
        });
        cancellation
    }

    pub(super) fn forget(&mut self, ended: &Cancellation) {
        self.0
            .retain(|scan| !scan.cancellation.is_the_same_as(ended));
    }

    fn keep_only(&mut self, is_still_wanted: impl Fn(&Path) -> bool) {
        self.0.retain(|scan| is_still_wanted(&scan.parent));
    }

    fn include(&self, folder: &Path) -> bool {
        self.0.iter().any(|scan| same_folder(&scan.parent, folder))
    }
}

impl State {
    pub(super) fn cancel_scans_of_unlisted_folders(&mut self) {
        let settings = &self.settings;
        self.folder_list
            .folder_opening
            .scans
            .keep_only(|parent| settings.lists_folder(parent));
    }

    pub(crate) fn is_scanning_subfolders_of(&self, folder: &Path) -> bool {
        self.folder_list.folder_opening.scans.include(folder)
    }
}
