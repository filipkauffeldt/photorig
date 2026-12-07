use std::sync::{Arc, Condvar, Mutex, MutexGuard};

#[derive(Clone, Default)]
pub(crate) struct WorkGate {
    held: Arc<(Mutex<bool>, Condvar)>,
}

impl WorkGate {
    #[cfg(test)]
    pub(crate) fn hold(&self) {
        *lock(&self.held.0) = true;
    }

    #[cfg(test)]
    pub(crate) fn release(&self) {
        *lock(&self.held.0) = false;
        self.held.1.notify_all();
    }

    pub(crate) fn wait_while_held(&self) {
        let (held, released) = &*self.held;
        let _released = released
            .wait_while(lock(held), |held| *held)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }
}

fn lock(held: &Mutex<bool>) -> MutexGuard<'_, bool> {
    held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
