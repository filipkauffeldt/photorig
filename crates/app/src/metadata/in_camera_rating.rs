use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use photorig_core::Rating;
use photorig_meta::{
    MetadataChange, MetadataPart, PhotoMetadata, dng_states_a_rating, existing_sidecar_of,
    is_raw_path, read_photo_metadata, write_metadata_change,
};
use photorig_preview::{CameraRating, read_camera_rating};

pub(crate) fn read_photo_metadata_showing_the_in_camera_rating(
    path: &Path,
) -> photorig_meta::Result<PhotoMetadata> {
    read_photo_metadata_showing(path, read_in_camera_rating)
}

pub(super) fn read_photo_metadata_showing(
    path: &Path,
    in_camera_rating_of: impl FnOnce(&Path) -> Option<Rating>,
) -> photorig_meta::Result<PhotoMetadata> {
    let mut metadata = read_photo_metadata(path)?;
    if metadata.rating == Rating::default()
        && is_raw_without_a_sidecar(path)
        && let Some(rating) = in_camera_rating_of(path)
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
    // why: a DNG is rated inside itself and never given a sidecar
    is_raw_path(path) && existing_sidecar_of(path).is_none() && !dng_states_a_rating(path)
}

fn read_in_camera_rating(path: &Path) -> Option<Rating> {
    let mut file = BufReader::new(File::open(path).ok()?);
    match read_camera_rating(&mut file).ok()? {
        CameraRating::Marked(rating) => Some(rating),
        CameraRating::Unrated | CameraRating::NotStated => None,
    }
}
