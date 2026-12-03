use std::sync::Condvar;
use std::sync::Mutex;

use super::{LoaderEvent, Shared, lock, loupe};
use crate::error::describe;
use crate::histogram::Histogram;

const MOST_WAITING: usize = 8;

#[derive(Default)]
struct Pending {
    newest_first: Vec<usize>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: Mutex<Pending>,
    ready: Condvar,
}

impl Queue {
    pub(super) fn want(&self, index: usize) {
        let mut pending = lock(&self.pending);
        pending.newest_first.retain(|&waiting| waiting != index);
        pending.newest_first.insert(0, index);
        pending.newest_first.truncate(MOST_WAITING);
        drop(pending);
        self.ready.notify_one();
    }

    fn take_newest(&self) -> Option<usize> {
        let mut pending = lock(&self.pending);
        loop {
            if pending.closed {
                return None;
            }
            if !pending.newest_first.is_empty() {
                return Some(pending.newest_first.remove(0));
            }
            pending = self
                .ready
                .wait(pending)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    pub(super) fn close(&self) {
        lock(&self.pending).closed = true;
        self.ready.notify_all();
    }
}

pub(super) fn work(shared: &Shared) {
    while let Some(index) = shared.histograms.take_newest() {
        compute_into(shared, index);
    }
}

pub(super) fn compute_into(shared: &Shared, index: usize) {
    let Some(item) = shared.item(index) else {
        return;
    };
    match loupe::screen_picture(&item) {
        Ok(picture) => shared.publish(LoaderEvent::HistogramComputed {
            index,
            histogram: Box::new(Histogram::of_luminance(&picture)),
        }),
        Err(error) => shared.publish(LoaderEvent::Failed {
            index,
            reason: describe(&error),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::Loader;
    use crate::loader::tests::{synthetic_items, wait_until};

    #[test]
    fn computes_the_histogram_of_a_photo_off_the_calling_thread() {
        let loader = Loader::new(synthetic_items(2), false);

        loader.want_histogram(1);

        let mut computed = Vec::new();
        wait_until("histogram", || {
            computed.extend(
                loader
                    .take_events()
                    .into_iter()
                    .filter_map(|event| match event {
                        LoaderEvent::HistogramComputed { index, histogram } => {
                            Some((index, histogram))
                        }
                        _ => None,
                    }),
            );
            !computed.is_empty()
        });
        assert_eq!(computed[0].0, 1);
        assert!(computed[0].1.heights().iter().any(|&height| height > 0.0));
    }

    #[test]
    fn the_photo_asked_for_last_is_computed_first() {
        let queue = Queue::default();

        for index in [3, 4, 5, 4] {
            queue.want(index);
        }

        assert_eq!(queue.take_newest(), Some(4));
        assert_eq!(queue.take_newest(), Some(5));
        assert_eq!(queue.take_newest(), Some(3));
    }

    #[test]
    fn a_closed_queue_hands_out_nothing() {
        let queue = Queue::default();
        queue.want(1);

        queue.close();

        assert_eq!(queue.take_newest(), None);
    }
}
