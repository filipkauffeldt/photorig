use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use photorig_core::Rating;
use photorig_meta::{
    MetadataChange, MetadataPart, MetadataTarget, PhotoMetadata, is_raw_path, metadata_target,
    read_photo_metadata, write_metadata_change,
};
use photorig_preview::RawInfo;

pub(crate) fn read_photo_metadata_showing_the_in_camera_rating(
    path: &Path,
) -> photorig_meta::Result<PhotoMetadata> {
    let mut metadata = read_photo_metadata(path)?;
    if metadata.rating == Rating::default()
        && let Some(rating) = in_camera_rating_for_a_new_sidecar(path)
    {
        metadata.rating = rating;
    }
    Ok(metadata)
}

// The camera's rating shows only while there is no sidecar, so the write that creates one
// records it.
pub(crate) fn write_change_keeping_the_in_camera_rating(
    path: &Path,
    change: &MetadataChange,
) -> photorig_meta::Result<()> {
    if !change.is_empty()
        && !change.changes(MetadataPart::Rating)
        && let Some(rating) = in_camera_rating_for_a_new_sidecar(path)
    {
        return write_metadata_change(path, &change.clone().and_rating(rating));
    }
    write_metadata_change(path, change)
}

pub(crate) fn in_camera_rating_for_a_new_sidecar(path: &Path) -> Option<Rating> {
    is_raw_without_a_sidecar(path)
        .then(|| read_in_camera_rating(path))
        .flatten()
}

fn is_raw_without_a_sidecar(path: &Path) -> bool {
    match metadata_target(path) {
        MetadataTarget::Sidecar(sidecar) => is_raw_path(path) && !sidecar.exists(),
        MetadataTarget::Embedded => false,
    }
}

fn read_in_camera_rating(path: &Path) -> Option<Rating> {
    let mut file = BufReader::new(File::open(path).ok()?);
    RawInfo::from_reader(&mut file).ok()?.in_camera_rating
}
