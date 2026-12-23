#[cfg(test)]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

#[derive(Clone, Default)]
pub(crate) struct WorkGate {
    held: Arc<(Mutex<bool>, Condvar)>,
    #[cfg(test)]
    panics_next: Arc<AtomicBool>,
    #[cfg(test)]
    arrivals: Arc<AtomicUsize>,
    #[cfg(test)]
    arrivals_let_through: Arc<AtomicUsize>,
}

impl WorkGate {
    #[cfg(test)]
    pub(crate) fn hold(&self) {
        self.arrivals_let_through.store(0, Ordering::SeqCst);
        *lock(&self.held.0) = true;
    }

    #[cfg(test)]
    pub(crate) fn hold_after(&self, more_arrivals: usize) {
        self.hold();
        self.arrivals_let_through
            .store(self.arrivals() + more_arrivals, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn arrivals(&self) -> usize {
        self.arrivals.load(Ordering::SeqCst)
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
        #[cfg(test)]
        if self.arrivals.fetch_add(1, Ordering::SeqCst)
            < self.arrivals_let_through.load(Ordering::SeqCst)
        {
            return;
        }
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
