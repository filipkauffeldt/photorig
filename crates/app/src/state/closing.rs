use rune::{CloseResponse, QuitResponse, Tx};

use super::{Overlay, State};

impl State {
    pub(crate) fn ask_before_closing(&mut self) -> CloseResponse {
        if self.ask_about_unsaved_template_before_closing() {
            return CloseResponse::Defer;
        }
        match self.no_work_is_running() {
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
        transaction.close_window();
    }

    fn show_quit_confirmation(&mut self) {
        self.commit_open_field();
        self.close_every_dialog();
        self.overlay = Overlay::QuitConfirmation;
    }

    pub(super) fn drop_quit_confirmation_once_work_ends(&mut self) {
        if matches!(self.overlay, Overlay::QuitConfirmation) && self.no_work_is_running() {
            self.close_overlay();
        }
    }

    fn no_work_is_running(&self) -> bool {
        self.ingest.is_idle() && self.batch_jobs.is_idle() && !self.uploads.is_preparing()
    }
}
