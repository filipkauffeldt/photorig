use std::sync::{Condvar, Mutex};

pub(crate) struct CardSlots {
    free: Mutex<usize>,
    freed: Condvar,
}

impl CardSlots {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            free: Mutex::new(count),
            freed: Condvar::new(),
        }
    }

    pub(crate) fn occupy(&self) -> OccupiedSlot<'_> {
        let free = self.free.lock().expect("the slot count is never poisoned");
        let mut free = self
            .freed
            .wait_while(free, |free| *free == 0)
            .expect("the slot count is never poisoned");
        *free -= 1;
        OccupiedSlot(self)
    }
}

pub(crate) struct OccupiedSlot<'a>(&'a CardSlots);

impl Drop for OccupiedSlot<'_> {
    fn drop(&mut self) {
        *self
            .0
            .free
            .lock()
            .expect("the slot count is never poisoned") += 1;
        self.0.freed.notify_one();
    }
}
