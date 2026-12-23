use std::collections::HashMap;
use std::sync::Mutex;

use super::lock;

#[derive(Clone, Copy)]
pub(super) struct Asked {
    pub(super) index: usize,
    forgettings_before: u32,
}

#[derive(Default)]
pub(super) struct Forgettings(Mutex<HashMap<usize, u32>>);

impl Forgettings {
    pub(super) fn asked_now(&self, index: usize) -> Asked {
        Asked {
            index,
            forgettings_before: lock(&self.0).get(&index).copied().unwrap_or(0),
        }
    }

    pub(super) fn add(&self, index: usize) {
        *lock(&self.0).entry(index).or_default() += 1;
    }

    pub(super) fn unless_forgotten_since(&self, asked: Asked, keep: impl FnOnce()) {
        let counts = lock(&self.0);
        if counts.get(&asked.index).copied().unwrap_or(0) == asked.forgettings_before {
            keep();
        }
    }
}
