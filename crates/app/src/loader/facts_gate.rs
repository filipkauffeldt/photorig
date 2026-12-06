use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Default)]
pub(crate) struct FactsGate {
    held: Arc<(Mutex<bool>, Condvar)>,
}

impl FactsGate {
    #[cfg(test)]
    pub(crate) fn hold(&self) {
        *super::lock(&self.held.0) = true;
    }

    #[cfg(test)]
    pub(crate) fn release(&self) {
        *super::lock(&self.held.0) = false;
        self.held.1.notify_all();
    }

    pub(super) fn wait_while_held(&self) {
        let (held, released) = &*self.held;
        let _released = released
            .wait_while(super::lock(held), |held| *held)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }
}
