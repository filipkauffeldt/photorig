#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

#[derive(Clone, Default)]
pub(crate) struct WorkGate {
    held: Arc<(Mutex<bool>, Condvar)>,
    #[cfg(test)]
    panics_next: Arc<AtomicBool>,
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

    #[cfg(test)]
    pub(crate) fn release_into_a_panic(&self) {
        self.panics_next.store(true, Ordering::SeqCst);
        self.release();
    }

    pub(crate) fn wait_while_held(&self) {
        let (held, released) = &*self.held;
        let _released = released
            .wait_while(lock(held), |held| *held)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        #[cfg(test)]
        assert!(
            !self.panics_next.swap(false, Ordering::SeqCst),
            "the work behind this gate is made to panic"
        );
    }
}

fn lock(held: &Mutex<bool>) -> MutexGuard<'_, bool> {
    held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
