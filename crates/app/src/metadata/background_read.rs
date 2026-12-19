use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use photorig_core::{ImageId, MetadataFields};
use photorig_meta::PhotoMetadata;

use crate::inbox::Post;

const PHOTOS_PER_BATCH: usize = 128;
const MOST_TIME_PER_BATCH: Duration = Duration::from_millis(50);

pub(crate) type ReadMetadata = Box<dyn Fn(&Path) -> photorig_meta::Result<PhotoMetadata> + Send>;

pub(crate) struct FieldsRead {
    pub(crate) photo: ImageId,
    pub(crate) fields: MetadataFields,
}

pub(crate) struct BackgroundRead {
    cancelled: Arc<AtomicBool>,
}

impl Drop for BackgroundRead {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

pub(crate) fn read_fields_in_background(
    photos: Vec<(ImageId, PathBuf)>,
    read: ReadMetadata,
    post: Post<Vec<FieldsRead>>,
) -> std::io::Result<BackgroundRead> {
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = cancelled.clone();
    std::thread::Builder::new()
        .name("fields-read".into())
        .spawn(move || {
            send_fields_in_batches(photos, &read, &post, &worker_cancelled, MOST_TIME_PER_BATCH);
        })?;
    Ok(BackgroundRead { cancelled })
}

fn send_fields_in_batches(
    photos: Vec<(ImageId, PathBuf)>,
    read: &ReadMetadata,
    post: &Post<Vec<FieldsRead>>,
    cancelled: &AtomicBool,
    most_time_per_batch: Duration,
) {
    let mut batch = Vec::with_capacity(PHOTOS_PER_BATCH);
    let mut last_delivery = Instant::now();
    for (photo, path) in photos {
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        let fields = read(&path).map(|metadata| metadata.fields);
        batch.push(FieldsRead {
            photo,
            fields: fields.unwrap_or_default(),
        });
        let is_due =
            batch.len() >= PHOTOS_PER_BATCH || last_delivery.elapsed() >= most_time_per_batch;
        if is_due {
            if !post.delivers(std::mem::take(&mut batch)) {
                return;
            }
            last_delivery = Instant::now();
        }
    }
    if !batch.is_empty() {
        post.send(batch);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    use super::*;
    use crate::inbox::Inbox;

    const PHOTO_COUNT: usize = 300;
    const NEVER: Duration = Duration::from_secs(3600);
    const LONG_ENOUGH: Duration = Duration::from_secs(30);

    fn unread_photos(count: usize) -> Vec<(ImageId, PathBuf)> {
        (0..count)
            .map(|index| (ImageId(index as u64), PathBuf::from(format!("{index}.jpg"))))
            .collect()
    }

    fn reading_nothing_but_empty_fields() -> ReadMetadata {
        Box::new(|_| Ok(PhotoMetadata::default()))
    }

    fn inbox_counting_wakes() -> (Inbox<Vec<FieldsRead>>, Arc<AtomicUsize>) {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = wakes.clone();
        let inbox = Inbox::default();
        inbox.wake_through(Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        }));
        (inbox, wakes)
    }

    #[test]
    fn delivers_every_photo_in_order_with_far_fewer_wakes_than_photos() {
        let (inbox, wakes) = inbox_counting_wakes();

        send_fields_in_batches(
            unread_photos(PHOTO_COUNT),
            &reading_nothing_but_empty_fields(),
            &inbox.post(),
            &AtomicBool::new(false),
            NEVER,
        );

        let delivered: Vec<ImageId> = inbox
            .take()
            .into_iter()
            .flatten()
            .map(|read| read.photo)
            .collect();
        let expected: Vec<ImageId> = (0..PHOTO_COUNT as u64).map(ImageId).collect();
        assert_eq!(delivered, expected);
        assert_eq!(
            wakes.load(Ordering::Relaxed),
            PHOTO_COUNT.div_ceil(PHOTOS_PER_BATCH)
        );
    }

    #[test]
    fn delivers_a_batch_older_than_the_time_limit_without_waiting_for_more_photos() {
        let (inbox, wakes) = inbox_counting_wakes();

        send_fields_in_batches(
            unread_photos(5),
            &reading_nothing_but_empty_fields(),
            &inbox.post(),
            &AtomicBool::new(false),
            Duration::ZERO,
        );

        assert_eq!(inbox.take().into_iter().flatten().count(), 5);
        assert_eq!(wakes.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn a_cancelled_read_opens_no_further_photos_and_delivers_nothing_more() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let opened_photos = Arc::new(AtomicUsize::new(0));
        let (counted, flag) = (opened_photos.clone(), cancelled.clone());
        let read: ReadMetadata = Box::new(move |_| {
            if counted.fetch_add(1, Ordering::Relaxed) + 1 == 3 {
                flag.store(true, Ordering::Release);
            }
            Ok(PhotoMetadata::default())
        });
        let (inbox, _) = inbox_counting_wakes();

        send_fields_in_batches(unread_photos(1000), &read, &inbox.post(), &cancelled, NEVER);

        assert_eq!(opened_photos.load(Ordering::Relaxed), 3);
        assert_eq!(inbox.take().into_iter().flatten().count(), 0);
    }

    #[test]
    fn a_read_whose_inbox_is_gone_stops_at_its_next_delivery() {
        let opened_photos = Arc::new(AtomicUsize::new(0));
        let counted = opened_photos.clone();
        let read: ReadMetadata = Box::new(move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
            Ok(PhotoMetadata::default())
        });
        let inbox = Inbox::default();
        let post = inbox.post();
        drop(inbox);

        send_fields_in_batches(
            unread_photos(1000),
            &read,
            &post,
            &AtomicBool::new(false),
            Duration::ZERO,
        );

        assert_eq!(opened_photos.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn dropping_the_handle_stops_the_worker_before_it_reads_another_photo() {
        let (started, first_read_started) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<()>();
        let opened_photos = Arc::new(AtomicUsize::new(0));
        let counted = opened_photos.clone();
        let read: ReadMetadata = Box::new(move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
            started.send(()).ok();
            released.recv().ok();
            Ok(PhotoMetadata::default())
        });
        let inbox = Inbox::default();
        let handle = read_fields_in_background(unread_photos(1000), read, inbox.post()).unwrap();
        first_read_started.recv_timeout(LONG_ENOUGH).unwrap();

        drop(handle);
        drop(release);

        let worker_has_ended = first_read_started.recv_timeout(LONG_ENOUGH);
        assert_eq!(worker_has_ended, Err(mpsc::RecvTimeoutError::Disconnected));
        assert_eq!(opened_photos.load(Ordering::Relaxed), 1);
    }
}
