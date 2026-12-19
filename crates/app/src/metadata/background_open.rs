use std::path::{Path, PathBuf};

use photorig_core::ImageId;
use photorig_meta::{MetaError, PhotoMetadata};

use super::background_read::ReadMetadata;
use super::edited_photos::Companion;
use crate::inbox::Post;
use crate::latest_request_worker::LatestRequestWorker;

pub(crate) struct OpenRequest {
    pub(crate) generation: u64,
    pub(crate) photo: ImageId,
    pub(crate) path: PathBuf,
    pub(crate) companion: Option<PathBuf>,
    pub(crate) read: ReadMetadata,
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

fn read_for_opening(request: OpenRequest) -> OpenRead {
    let metadata = (request.read)(&request.path);
    let companion = request
        .companion
        .and_then(|jpeg| read_companion(&jpeg, &request.read));
    OpenRead {
        generation: request.generation,
        photo: request.photo,
        path: request.path,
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
