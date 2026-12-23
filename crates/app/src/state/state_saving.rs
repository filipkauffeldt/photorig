use std::sync::Arc;

use photorig_state::QueuedUploadKey;
use rune::Waker;

use super::State;
use crate::metadata::FoldedGroup;
use crate::saved_state::{Change, NotSaved, SavedState, StateWriter};
use crate::upload::queue_file::SavedJob;

impl State {
    pub(crate) fn restore_the_saved_state(&mut self, saved: SavedState, writer: StateWriter) {
        self.folder_list
            .restore_the_saved_folders(saved.folder_history, saved.folder_views_oldest_first);
        self.metadata_tools.recent_templates = saved.recent_templates;
        self.dialog_folders = saved.dialog_folders;
        self.uploads_ui.last_destination = saved.last_destination;
        self.window.panels = saved.panels;
        self.sidebar_layout = saved.sidebar_layout;
        self.ingest.options = saved.ingest_options;
        self.metadata_tools.active_template_file = saved.active_template;
        self.browsing
            .set_thumbnails_per_row(saved.thumbnails_per_row);
        self.uploads
            .keep_saved_by(writer.clone(), saved.upload_marks);
        self.state_writer = writer;
    }

    pub(crate) fn restore_the_upload_queue(&mut self, queued: Vec<(QueuedUploadKey, SavedJob)>) {
        if queued.is_empty() {
            return;
        }
        let codes = Arc::new(self.metadata_tools.codes().set().clone());
        self.uploads.restore(queued, &codes);
    }

    pub(crate) fn save_folder_history(&self) {
        self.state_writer
            .save(Change::FolderHistory(self.folder_list.history.clone()));
    }

    pub(crate) fn save_recent_templates(&self) {
        let templates = self.metadata_tools.recent_templates.clone();
        self.state_writer.save(Change::RecentTemplates(templates));
    }

    pub(super) fn save_dialog_folders(&self) {
        self.state_writer
            .save(Change::DialogFolders(self.dialog_folders.clone()));
    }

    pub(super) fn save_last_destination(&self) {
        if let Some(name) = &self.uploads_ui.last_destination {
            self.state_writer
                .save(Change::LastDestination(name.clone()));
        }
    }

    pub(crate) fn save_panels(&self) {
        self.state_writer.save(Change::Panels(self.window.panels));
    }

    pub(super) fn save_ingest_options(&self) {
        let options = self.ingest.options.clone();
        self.state_writer.save(Change::IngestOptions(options));
    }

    pub(super) fn save_active_template(&self) {
        let template = self.metadata_tools.active_template_file.clone();
        self.state_writer.save(Change::ActiveTemplate(template));
    }

    pub(super) fn save_thumbnails_per_row(&self) {
        let per_row = self.browsing.grid().thumbnails_per_row();
        self.state_writer.save(Change::ThumbnailsPerRow(per_row));
    }

    pub(crate) fn toggle_sidebar_group(&mut self, group: FoldedGroup) {
        self.sidebar_layout.toggle_group(group);
        self.state_writer
            .save(Change::SidebarLayout(self.sidebar_layout.clone()));
    }

    pub(crate) fn wait_for_the_state_to_be_written(&self) {
        self.state_writer.wait_until_written();
    }

    pub(crate) fn apply_state_write_failures(&mut self) -> bool {
        let failures = self.state_writer.take_failures();
        let failed = !failures.is_empty();
        for failure in failures {
            let (summary, error) = match &failure {
                NotSaved::UploadQueue(error) => ("Upload queue not saved", error),
                NotSaved::State(error) => ("State not saved", error),
            };
            self.notices.report_problem(summary, error);
        }
        failed
    }

    pub(crate) fn wake_state_writes_through(&self, waker: Waker) {
        self.state_writer.wake_through(waker);
    }
}
