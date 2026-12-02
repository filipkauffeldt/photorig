use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use cull_core::Rating;
use cull_meta::{MetadataTarget, PhotoMetadata, is_raw_path, metadata_target, read_photo_metadata};
use cull_preview::NefInfo;

pub(crate) fn read_photo_metadata_showing_the_in_camera_rating(
    path: &Path,
) -> cull_meta::Result<PhotoMetadata> {
    let mut metadata = read_photo_metadata(path)?;
    if metadata.rating.0 == 0
        && is_raw_without_a_sidecar(path)
        && let Some(rating) = read_in_camera_rating(path)
    {
        metadata.rating = rating;
    }
    Ok(metadata)
}

fn is_raw_without_a_sidecar(path: &Path) -> bool {
    match metadata_target(path) {
        MetadataTarget::Sidecar(sidecar) => is_raw_path(path) && !sidecar.exists(),
        MetadataTarget::Embedded => false,
    }
}

fn read_in_camera_rating(path: &Path) -> Option<Rating> {
    let mut file = BufReader::new(File::open(path).ok()?);
    NefInfo::from_reader(&mut file).ok()?.in_camera_rating
}
