use rune::Tx;

use super::State;
use super::notices::ToastExpiry;

impl State {
    pub(crate) fn expire_toast(&mut self, now: f64, transaction: &mut Tx) -> bool {
        match self.notices.expire_toast(now) {
            ToastExpiry::NoToast | ToastExpiry::StillShowing => false,
            ToastExpiry::Wait(duration) => {
                transaction.wake_after(duration);
                false
            }
            ToastExpiry::Expired => true,
        }
    }
}
