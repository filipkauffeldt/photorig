use std::sync::Condvar;
use std::sync::Mutex;

use rune::Pixels;

use super::{LoaderEvent, Shared, lock, loupe};
use crate::error::describe;
use crate::histogram::Histogram;

const MOST_WAITING: usize = 8;

#[derive(Default)]
struct Pending {
    newest_first: Vec<(usize, Option<Pixels>)>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: Mutex<Pending>,
    ready: Condvar,
}

impl Queue {
    pub(super) fn want(&self, index: usize, shown: Option<Pixels>) {
        let mut pending = lock(&self.pending);
        pending
            .newest_first
            .retain(|(waiting, _)| *waiting != index);
        pending.newest_first.insert(0, (index, shown));
        pending.newest_first.truncate(MOST_WAITING);
        drop(pending);
        self.ready.notify_one();
    }

    fn take_newest(&self) -> Option<(usize, Option<Pixels>)> {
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
    while let Some((index, shown)) = shared.histograms.take_newest() {
        compute_into(shared, index, shown.as_ref());
    }
}

pub(super) fn compute_into(shared: &Shared, index: usize, shown: Option<&Pixels>) {
    let Some(item) = shared.item(index) else {
        return;
    };
    let of_the_shown_picture =
        shown.and_then(|pixels| pixels.with_rgba(|_, _, rgba| Histogram::of_rgba_luminance(rgba)));
    let histogram = match of_the_shown_picture {
        Some(histogram) => Ok(histogram),
        None => loupe::screen_picture(&item).map(|picture| Histogram::of_luminance(&picture)),
    };
    match histogram {
        Ok(histogram) => shared.publish(LoaderEvent::HistogramComputed {
            index,
            histogram: Box::new(histogram),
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

        loader.want_histogram(1, None);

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
            queue.want(index, None);
        }

        let newest = || queue.take_newest().map(|(index, _)| index);
        assert_eq!(newest(), Some(4));
        assert_eq!(newest(), Some(5));
        assert_eq!(newest(), Some(3));
    }

    #[test]
    fn a_closed_queue_hands_out_nothing() {
        let queue = Queue::default();
        queue.want(1, None);

        queue.close();

        assert!(queue.take_newest().is_none());
    }
}
