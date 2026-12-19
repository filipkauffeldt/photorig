use std::path::PathBuf;
use std::sync::Arc;

use super::memory::RememberedView;
use super::saved_views::saved_view_of;
use crate::config_files;
use crate::error::AppError;
use crate::folder_views_file::{FolderViewsFile, FolderViewsFileError};
use crate::latest_request_worker::LatestRequestWorker;

pub(super) struct FolderViewsToWrite {
    pub(super) destination: PathBuf,
    pub(super) views: Vec<Arc<RememberedView>>,
}

#[derive(Debug, thiserror::Error)]
enum FolderViewsWriteError {
    #[error(transparent)]
    Unencodable(FolderViewsFileError),
    #[error(transparent)]
    Unwritable(AppError),
}

pub(super) struct FolderViewsWriter {
    worker: LatestRequestWorker<FolderViewsToWrite>,
}

impl FolderViewsWriter {
    pub(super) fn new() -> Self {
        Self::serving_with(write_the_folder_views_and_report_failure)
    }

    pub(super) fn serving_with(serve: impl Fn(FolderViewsToWrite) + Send + Sync + 'static) -> Self {
        Self {
            worker: LatestRequestWorker::new("folder-views-write", serve),
        }
    }

    pub(super) fn write_the_latest(&mut self, request: FolderViewsToWrite) {
        if let Err(failure) = self.worker.request(request) {
            eprintln!("folder state: cannot start the writer: {failure}");
        }
    }

    pub(super) fn wait_until_written(&self) {
        self.worker.wait_until_idle();
    }
}

impl Drop for FolderViewsWriter {
    fn drop(&mut self) {
        self.wait_until_written();
    }
}

fn write_the_folder_views_and_report_failure(request: FolderViewsToWrite) {
    if let Err(failure) = write_the_folder_views(request) {
        eprintln!("folder state: {failure}");
    }
}

fn write_the_folder_views(request: FolderViewsToWrite) -> Result<(), FolderViewsWriteError> {
    let file = FolderViewsFile::new(
        request
            .views
            .iter()
            .map(|view| saved_view_of(view))
            .collect(),
    );
    let folder_views_toml = file.to_toml().map_err(FolderViewsWriteError::Unencodable)?;
    config_files::write_file(&request.destination, &folder_views_toml)
        .map_err(FolderViewsWriteError::Unwritable)
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    use super::*;
    use crate::folder_identity::ViewedFolders;
    use crate::folder_views_file;
    use crate::state::Filter;

    const PATIENCE: Duration = Duration::from_secs(30);

    fn request_to_write_to(destination: &str) -> FolderViewsToWrite {
        FolderViewsToWrite {
            destination: PathBuf::from(destination),
            views: Vec::new(),
        }
    }

    fn view_with_the_cursor_on(folder: &std::path::Path, photo: &str) -> Arc<RememberedView> {
        Arc::new(RememberedView {
            folders: ViewedFolders::These(crate::folder_identity::FolderSet::one(folder)),
            selected: Vec::new(),
            anchor: None,
            cursor: Some(folder.join(photo)),
            photos_around_the_cursor: vec![folder.join(photo)],
            compare_panes: Vec::new(),
            filter: Filter::default(),
            search_is_open: false,
            place: None,
        })
    }

    #[test]
    fn rapid_requests_write_only_the_latest_views() {
        let (started, busy) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let (served, writes) = mpsc::channel();
        let mut writer = FolderViewsWriter::serving_with(move |request| {
            started.send(()).unwrap();
            released.lock().unwrap().recv_timeout(PATIENCE).ok();
            served.send(request.destination).unwrap();
        });
        writer.write_the_latest(request_to_write_to("first"));
        busy.recv_timeout(PATIENCE).unwrap();

        for name in ["second", "third", "fourth"] {
            writer.write_the_latest(request_to_write_to(name));
        }
        release.send(()).unwrap();
        release.send(()).unwrap();
        writer.wait_until_written();

        let written: Vec<PathBuf> = writes.try_iter().collect();
        assert_eq!(written, [PathBuf::from("first"), PathBuf::from("fourth")]);
    }

    #[test]
    fn waiting_until_written_returns_after_the_slow_write_is_done() {
        let (served, writes) = mpsc::channel();
        let mut writer = FolderViewsWriter::serving_with(move |request| {
            std::thread::sleep(Duration::from_millis(100));
            served.send(request.destination).unwrap();
        });
        writer.write_the_latest(request_to_write_to("slow"));

        writer.wait_until_written();

        assert_eq!(writes.try_iter().count(), 1);
    }

    #[test]
    fn dropping_the_writer_finishes_the_write_still_waiting() {
        let (served, writes) = mpsc::channel();
        let mut writer = FolderViewsWriter::serving_with(move |request| {
            std::thread::sleep(Duration::from_millis(100));
            served.send(request.destination).unwrap();
        });
        writer.write_the_latest(request_to_write_to("last words"));

        drop(writer);

        assert_eq!(
            writes.try_iter().collect::<Vec<_>>(),
            [PathBuf::from("last words")]
        );
    }

    #[test]
    fn written_views_load_back_from_the_file() {
        let config = tempfile::tempdir().unwrap();
        let destination = config.path().join("folder-views.toml");
        let mut writer = FolderViewsWriter::new();

        writer.write_the_latest(FolderViewsToWrite {
            destination: destination.clone(),
            views: vec![view_with_the_cursor_on(config.path(), "b.jpg")],
        });
        writer.wait_until_written();

        let saved = folder_views_file::load(&destination).unwrap().unwrap();
        assert_eq!(saved.folders.len(), 1);
        assert_eq!(saved.folders[0].cursor.as_deref(), Some("b.jpg"));
    }

    #[test]
    fn a_file_that_cannot_be_written_is_a_failure_and_not_a_panic() {
        let config = tempfile::tempdir().unwrap();

        let written = write_the_folder_views(FolderViewsToWrite {
            destination: config.path().to_owned(),
            views: Vec::new(),
        });

        assert!(matches!(written, Err(FolderViewsWriteError::Unwritable(_))));
    }
}
