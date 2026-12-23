use std::sync::Condvar;
use std::sync::Mutex;

use rune::Pixels;

use super::forgettings::{Asked, Forgettings};
use super::{LoaderEvent, Shared, lock, loupe};
use crate::contained_panic::contain_a_panic;
use crate::display_color::DisplayColors;
use crate::error::describe;
use crate::histogram::{Histogram, PictureKind};

const MOST_WAITING: usize = 8;

#[derive(Clone)]
pub(crate) struct HistogramRequest {
    pub(crate) index: usize,
    pub(crate) shown: Option<Pixels>,
    pub(crate) kind: PictureKind,
}

impl HistogramRequest {
    pub(crate) fn from_the_file(index: usize) -> Self {
        Self {
            index,
            shown: None,
            kind: PictureKind::File,
        }
    }
}

#[derive(Default)]
struct Pending {
    newest_first: Vec<(Asked, HistogramRequest)>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: Mutex<Pending>,
    ready: Condvar,
}

impl Queue {
    pub(super) fn want(&self, request: HistogramRequest, forgettings: &Forgettings) {
        let asked = forgettings.asked_now(request.index);
        let mut pending = lock(&self.pending);
        pending
            .newest_first
            .retain(|(waiting, _)| waiting.index != asked.index);
        pending.newest_first.insert(0, (asked, request));
        pending.newest_first.truncate(MOST_WAITING);
        drop(pending);
        self.ready.notify_one();
    }

    fn take_newest(&self) -> Option<(Asked, HistogramRequest)> {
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
    while let Some((asked, request)) = shared.histograms.take_newest() {
        let computed = contain_a_panic(|| {
            shared.histogram_gate.wait_while_held();
            compute_into(shared, asked, &request);
        });
        if let Err(stopped) = computed {
            shared.report_a_stopped_decode(asked, stopped);
        }
    }
}

pub(super) fn compute_into(shared: &Shared, asked: Asked, request: &HistogramRequest) {
    let index = asked.index;
    if (shared.item(index)).is_some_and(|item| item.has_no_full_picture()) {
        return;
    }
    let shown_with_stored_values = request
        .shown
        .as_ref()
        .filter(|_| !is_converted_for_display(shared, index));
    let histogram = match shown_with_stored_values.and_then(histogram_of_the_picture) {
        Some(histogram) => Ok(histogram),
        None => {
            let Some(item) = shared.item(index) else {
                return;
            };
            loupe::screen_picture(&item).map(|picture| Histogram::of_luminance(&picture))
        }
    };
    match histogram {
        Ok(histogram) => shared.publish_unless_forgotten(
            asked,
            LoaderEvent::HistogramComputed {
                index,
                histogram: Box::new(histogram),
                kind: request.kind,
            },
        ),
        Err(error) if error.is_hevc_picture() => shared.mark_hevc_picture(asked),
        Err(error) => shared.report_failure(asked, describe(&error)),
    }
}

fn is_converted_for_display(shared: &Shared, index: usize) -> bool {
    shared
        .item(index)
        .is_some_and(|item| DisplayColors::of(&item).changes_pixels())
}

fn histogram_of_the_picture(picture: &Pixels) -> Option<Histogram> {
    picture.with_rgba(|_, _, rgba| Histogram::of_rgba_luminance(rgba))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display_color::DisplayColors;
    use crate::display_color::tests::adobe_rgb_photo_in;
    use crate::library::Item;
    use crate::loader::Loader;
    use crate::loader::tests::{synthetic_items, wait_until};

    #[test]
    fn computes_the_histogram_of_a_photo_off_the_calling_thread() {
        let loader = Loader::new(synthetic_items(2), false);

        loader.want_histogram(HistogramRequest::from_the_file(1));

        let mut computed = Vec::new();
        wait_until("histogram", || {
            computed.extend(
                loader
                    .take_events()
                    .into_iter()
                    .filter_map(|event| match event {
                        LoaderEvent::HistogramComputed {
                            index, histogram, ..
                        } => Some((index, histogram)),
                        _ => None,
                    }),
            );
            !computed.is_empty()
        });
        assert_eq!(computed[0].0, 1);
        assert!(computed[0].1.heights().iter().any(|&height| height > 0.0));
    }

    #[test]
    fn a_histogram_that_panics_is_reported_and_the_next_one_is_computed() {
        let loader = Loader::new(synthetic_items(2), false);
        loader.shared.histogram_gate.release_into_a_panic();

        loader.want_histogram(HistogramRequest::from_the_file(0));
        let mut events = Vec::new();
        wait_until("the failed histogram", || {
            events.extend(loader.take_events());
            (events.iter()).any(|event| matches!(event, LoaderEvent::Failed { index: 0, .. }))
        });
        loader.want_histogram(HistogramRequest::from_the_file(1));

        wait_until("the next histogram", || {
            (loader.take_events().iter())
                .any(|event| matches!(event, LoaderEvent::HistogramComputed { index: 1, .. }))
        });
        assert!(loader.is_unreadable(0));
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

        loader.want_histogram(HistogramRequest {
            index: 0,
            shown: Some(shown),
            kind: PictureKind::LoupeScreen,
        });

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

        loader.want_histogram(HistogramRequest::from_the_file(0));

        let events = loader.take_events();
        assert!((events.iter()).any(|event| matches!(event, LoaderEvent::Failed { index: 0, .. })));
    }

    #[test]
    fn the_photo_asked_for_last_is_computed_first() {
        let queue = Queue::default();

        for index in [3, 4, 5, 4] {
            queue.want(
                HistogramRequest::from_the_file(index),
                &Forgettings::default(),
            );
        }

        let newest = || queue.take_newest().map(|(asked, _)| asked.index);
        assert_eq!(newest(), Some(4));
        assert_eq!(newest(), Some(5));
        assert_eq!(newest(), Some(3));
    }

    #[test]
    fn a_closed_queue_hands_out_nothing() {
        let queue = Queue::default();
        queue.want(HistogramRequest::from_the_file(1), &Forgettings::default());

        queue.close();

        assert!(queue.take_newest().is_none());
    }

    #[test]
    fn describes_the_stored_values_of_an_adobe_rgb_photo_not_the_converted_ones_shown() {
        let folder = tempfile::tempdir().unwrap();
        let photo = adobe_rgb_photo_in(folder.path());
        let stored = Histogram::of_luminance(&photo.thumbnail(64).unwrap());
        let shown = Pixels::new();
        DisplayColors::of(&photo).show(&shown, photo.thumbnail(64).unwrap());
        let loader = Loader::new(vec![photo].into(), true);

        loader.want_histogram(HistogramRequest {
            index: 0,
            shown: Some(shown),
            kind: PictureKind::LoupeScreen,
        });

        let computed = loader
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                LoaderEvent::HistogramComputed { histogram, .. } => Some(*histogram),
                _ => None,
            });
        assert_eq!(computed, Some(stored));
    }
}
