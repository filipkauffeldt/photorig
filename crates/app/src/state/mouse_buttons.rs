use photorig_core::Action;
use rune::{PointerButton, Tx};

use super::{Overlay, State};

impl State {
    pub(crate) fn step_through_photos_by_mouse_button(
        &mut self,
        button: PointerButton,
        transaction: &mut Tx,
    ) -> bool {
        let Some(step) = photo_step_of(button) else {
            return false;
        };
        if !self.library_has_the_pointer() {
            return false;
        }
        transaction.instant();
        self.apply(step, transaction)
    }

    fn library_has_the_pointer(&self) -> bool {
        matches!(self.overlay.top, Overlay::None) && self.shown_problem_details().is_none()
    }
}

fn photo_step_of(button: PointerButton) -> Option<Action> {
    match button {
        PointerButton::Back => Some(Action::PrevImage),
        PointerButton::Forward => Some(Action::NextImage),
        _ => None,
    }
}
