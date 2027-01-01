use rune::{CloseResponse, QuitResponse, Tx};

use super::{Overlay, State};

impl State {
    pub(crate) fn ask_before_closing(&mut self) -> CloseResponse {
        if self.ask_about_unsaved_template_before_closing() {
            return CloseResponse::Defer;
        }
        self.commit_open_field();
        match self.nothing_would_be_lost_by_closing() {
            true => CloseResponse::Close,
            false => {
                self.show_quit_confirmation();
                CloseResponse::Defer
            }
        }
    }

    pub(crate) fn ask_before_quitting(&mut self) -> QuitResponse {
        match self.ask_before_closing() {
            CloseResponse::Close => QuitResponse::Quit,
            CloseResponse::Defer => QuitResponse::Defer,
        }
    }

    pub(crate) fn quit_despite_running_work(&mut self, transaction: &mut Tx) {
        self.close_overlay();
        if !self.close_once_held_work_is_written() {
            transaction.close_window();
        }
    }

    pub(crate) fn retry_unsaved_metadata_then_quit(&mut self, transaction: &mut Tx) {
        self.metadata.retry_unsaved();
        if self.nothing_would_be_lost_by_closing() {
            self.quit_despite_running_work(transaction);
        }
    }

    pub(super) fn close_unless_metadata_is_unsaved(&mut self, transaction: &mut Tx) {
        self.commit_open_field();
        self.metadata.wait_for_saves();
        match self.metadata.unsaved().is_empty() {
            true => transaction.close_window(),
            false => self.show_quit_confirmation(),
        }
    }

    fn show_quit_confirmation(&mut self) {
        self.close_every_dialog();
        self.overlay.top = Overlay::QuitConfirmation;
    }

    pub(super) fn drop_quit_confirmation_once_work_ends(&mut self) {
        let nothing_left_to_ask = self.no_work_is_running() && self.metadata.unsaved().is_empty();
        if matches!(self.overlay.top, Overlay::QuitConfirmation) && nothing_left_to_ask {
            self.close_overlay();
        }
    }

    // Waiting for saves while work runs would freeze the window behind a slow disk.
    fn nothing_would_be_lost_by_closing(&mut self) -> bool {
        if !self.no_work_is_running() {
            return false;
        }
        self.metadata.wait_for_saves();
        self.metadata.unsaved().is_empty()
    }

    fn no_work_is_running(&self) -> bool {
        self.ingest.is_idle()
            && !self.batch_jobs.would_lose_work_when_stopped()
            && !self.uploads.preparations.is_preparing()
    }
}
