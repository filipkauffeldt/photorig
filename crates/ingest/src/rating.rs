use std::fs::File;

use photorig_preview::{CameraRating, read_camera_rating};

use crate::listing::{FileKind, Shot, SourceFile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhotoRating {
    Read(CameraRating),
    Unreadable,
}

// Never leaves out a photo that may be rated. A file without a rating field defers to its pair, and
// a shot none of whose files state anything is kept.
pub(crate) fn passes_rated_only(shot: &Shot) -> bool {
    match shot.primary.kind {
        FileKind::Video | FileKind::VoiceMemo | FileKind::CardSidecar => return false,
        FileKind::Raw
        | FileKind::Jpeg
        | FileKind::Heif
        | FileKind::OtherPhoto
        | FileKind::Other => {}
    }
    let mut states_no_stars = false;
    for photo in [Some(&shot.primary), shot.companion.as_ref()]
        .into_iter()
        .flatten()
    {
        match rating_of(photo) {
            PhotoRating::Read(CameraRating::Marked(rating)) if rating.stars() > 0 => return true,
            PhotoRating::Unreadable => return true,
            PhotoRating::Read(CameraRating::Marked(_) | CameraRating::Unrated) => {
                states_no_stars = true;
            }
            PhotoRating::Read(CameraRating::NotStated) => {}
        }
    }
    !states_no_stars
}

fn rating_of(photo: &SourceFile) -> PhotoRating {
    match photo.kind {
        FileKind::Raw | FileKind::Jpeg | FileKind::Heif => File::open(&photo.path)
            .ok()
            .and_then(|mut file| read_camera_rating(&mut file).ok())
            .map_or(PhotoRating::Unreadable, PhotoRating::Read),
        FileKind::OtherPhoto
        | FileKind::VoiceMemo
        | FileKind::CardSidecar
        | FileKind::Video
        | FileKind::Other => PhotoRating::Unreadable,
    }
}
