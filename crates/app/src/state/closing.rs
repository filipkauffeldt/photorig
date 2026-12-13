use rune::{CloseResponse, QuitResponse, Tx};

use super::{Capture, Overlay, State};

impl State {
    pub(crate) fn ask_before_closing(&mut self) -> CloseResponse {
        if self.ask_about_unsaved_template_before_closing() {
            return CloseResponse::Defer;
        }
        match self.ingest.is_idle() {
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

    pub(crate) fn quit_despite_ingest(&mut self, transaction: &mut Tx) {
        self.close_overlay();
        transaction.close_window();
    }

    fn show_quit_confirmation(&mut self) {
        self.commit_open_field();
        self.settings_window.capture = Capture::Idle;
        self.overlay = Overlay::QuitConfirmation;
    }

    pub(super) fn drop_quit_confirmation_once_ingest_ends(&mut self) {
        if matches!(self.overlay, Overlay::QuitConfirmation) && self.ingest.is_idle() {
            self.close_overlay();
        }
    }
}
