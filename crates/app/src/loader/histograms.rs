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
    let histogram = match shown.and_then(histogram_of_the_picture) {
        Some(histogram) => Ok(histogram),
        None => {
            let Some(item) = shared.item(index) else {
                return;
            };
            loupe::screen_picture(&item).map(|picture| Histogram::of_luminance(&picture))
        }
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

fn histogram_of_the_picture(picture: &Pixels) -> Option<Histogram> {
    picture.with_rgba(|_, _, rgba| Histogram::of_rgba_luminance(rgba))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Item;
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
    fn a_shown_picture_gives_the_histogram_without_reading_the_photo() {
        let missing_photo = Item::File {
            path: "no/such/photo.jpg".into(),
            companion: None,
            voice_memo: None,
        };
        let loader = Loader::new(vec![missing_photo].into(), true);
        let shown = Pixels::new();
        shown.set(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]);

        loader.want_histogram(0, Some(shown));

        let events = loader.take_events();
        assert!(
            (events.iter())
                .any(|event| matches!(event, LoaderEvent::HistogramComputed { index: 0, .. }))
        );
    }

    #[test]
    fn without_a_shown_picture_the_photo_is_read() {
        let missing_photo = Item::File {
            path: "no/such/photo.jpg".into(),
            companion: None,
            voice_memo: None,
        };
        let loader = Loader::new(vec![missing_photo].into(), true);

        loader.want_histogram(0, None);

        let events = loader.take_events();
        assert!((events.iter()).any(|event| matches!(event, LoaderEvent::Failed { index: 0, .. })));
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
