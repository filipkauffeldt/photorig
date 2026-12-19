use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use photorig_core::ImageId;
use photorig_meta::{MetaError, PhotoMetadata};

use super::background_read::ReadMetadata;
use super::edited_photos::Companion;
use crate::inbox::Post;
use crate::latest_request_worker::LatestRequestWorker;
use crate::work_gate::WorkGate;

pub(crate) struct OpenRequest {
    pub(crate) generation: u64,
    pub(crate) photo: ImageId,
    pub(crate) path: PathBuf,
    pub(crate) companion: Option<PathBuf>,
    pub(crate) read: ReadMetadata,
}

pub(crate) struct OpenWanted {
    pub(crate) photo: ImageId,
    pub(crate) path: PathBuf,
    pub(crate) companion: Option<PathBuf>,
}

pub(crate) struct OpeningSeveral {
    cancelled: Arc<AtomicBool>,
}

impl Drop for OpeningSeveral {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct OpenRead {
    pub(crate) generation: u64,
    pub(crate) photo: ImageId,
    pub(crate) path: PathBuf,
    pub(crate) metadata: Result<PhotoMetadata, MetaError>,
    pub(crate) companion: Option<Companion>,
}

pub(crate) fn open_worker(post: Post<OpenRead>) -> LatestRequestWorker<OpenRequest> {
    LatestRequestWorker::new("metadata-open", move |request| {
        post.send(read_for_opening(request));
    })
}

pub(crate) fn open_each_in_background(
    wanted: Vec<OpenWanted>,
    generation: u64,
    read: ReadMetadata,
    gate: WorkGate,
    post: Post<OpenRead>,
) -> std::io::Result<OpeningSeveral> {
    let cancelled = Arc::new(AtomicBool::new(false));
    let stop_asked = cancelled.clone();
    std::thread::Builder::new()
        .name("metadata-open-several".into())
        .spawn(move || {
            read_each_until_stopped(wanted, generation, &read, &gate, &stop_asked, &post)
        })?;
    Ok(OpeningSeveral { cancelled })
}

fn read_each_until_stopped(
    wanted: Vec<OpenWanted>,
    generation: u64,
    read: &ReadMetadata,
    gate: &WorkGate,
    stop_asked: &AtomicBool,
    post: &Post<OpenRead>,
) {
    for photo in wanted {
        gate.wait_while_held();
        if stop_asked.load(Ordering::Relaxed) {
            return;
        }
        if !post.delivers(read_photo_for_opening(generation, photo, read)) {
            return;
        }
    }
}

fn read_for_opening(request: OpenRequest) -> OpenRead {
    read_photo_for_opening(
        request.generation,
        OpenWanted {
            photo: request.photo,
            path: request.path,
            companion: request.companion,
        },
        &request.read,
    )
}

fn read_photo_for_opening(generation: u64, wanted: OpenWanted, read: &ReadMetadata) -> OpenRead {
    let metadata = read(&wanted.path);
    let companion = wanted
        .companion
        .and_then(|jpeg| read_companion(&jpeg, read));
    OpenRead {
        generation,
        photo: wanted.photo,
        path: wanted.path,
        metadata,
        companion,
    }
}

fn read_companion(jpeg: &Path, read: &ReadMetadata) -> Option<Companion> {
    let metadata = read(jpeg).ok()?;
    Some(Companion {
        path: jpeg.to_owned(),
        orientation: metadata.orientation,
    })
}
