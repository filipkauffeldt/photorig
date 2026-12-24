use std::fs::{self, File};
use std::path::{Path, PathBuf};

use photorig_core::LARGEST_CLIP_PICTURE;
use photorig_meta::read_jpeg_segments;
use photorig_preview::{Error, MovieInfo, Preview, RawInfo, RgbaImage, jpeg_frame_size};

use crate::display_color::DisplayColors;
use crate::error::AppError;
use crate::facts::read_movie_info;
use crate::jpeg_thumbnail::decode_jpeg_thumbnail;
use crate::library::preview_error;

pub(crate) fn decode_clip_picture(
    video: &Path,
    long_edge: u32,
) -> Result<(RgbaImage, DisplayColors), AppError> {
    let movie = movie_for_pictures(video);
    decode_picture_of_movie(video, &movie, long_edge)
}

// A clip that cannot be read holds no picture, and may still have one in a file of its own.
pub(crate) fn movie_for_pictures(video: &Path) -> MovieInfo {
    read_movie_info(video).unwrap_or_default()
}

pub(crate) fn decode_picture_of_movie(
    video: &Path,
    movie: &MovieInfo,
    long_edge: u32,
) -> Result<(RgbaImage, DisplayColors), AppError> {
    if movie.pictures.is_empty()
        && let Some(picture) = picture_file_of(video)
    {
        // Turned by its own Exif block alone: whether a camera stores it upright is not known.
        return decode_jpeg_thumbnail(&picture, long_edge);
    }
    let failure = |source| preview_error(video, source);
    let bytes = read_stored_picture(video, movie.picture_for(long_edge)).map_err(failure)?;
    let image = movie
        .upright_picture(&bytes, Some(long_edge))
        .map_err(failure)?;
    Ok((image, DisplayColors::of_jpeg(&bytes)))
}

// The JPEG a camera or ingest keeps in a file of its own, for a clip that stores none.
pub(crate) fn picture_file_of(video: &Path) -> Option<PathBuf> {
    photorig_core::clip_picture(video).filter(|picture| {
        fs::metadata(picture).is_ok_and(|found| (1..=LARGEST_CLIP_PICTURE).contains(&found.len()))
    })
}

pub(crate) fn upright_size_of_picture_file(picture: &Path) -> Option<(u32, u32)> {
    let bytes = fs::read(picture).ok()?;
    let (width, height) = jpeg_frame_size(&bytes)?;
    let turned = read_jpeg_segments(bytes.as_slice())
        .ok()?
        .exif_tiff()
        .and_then(|tiff| RawInfo::from_bytes(tiff).ok())
        .is_some_and(|exif| exif.orientation.swaps_dimensions());
    Some(if turned {
        (height, width)
    } else {
        (width, height)
    })
}

pub(crate) fn read_stored_picture(
    video: &Path,
    picture: Option<&Preview>,
) -> photorig_preview::Result<Vec<u8>> {
    let picture = picture.ok_or(Error::NoPreview)?;
    picture.read(&mut File::open(video)?)
}

#[cfg(test)]
pub(crate) mod tests {
    use photorig_preview::{RgbaImage, encode_jpeg};
    use rune::Pixels;

    use super::*;
    use crate::display_color::tests::{adobe_rgb_photo_in, assert_shows_adobe_rgb_in_srgb};

    pub(crate) fn grey_jpeg(width: u32, height: u32) -> Vec<u8> {
        let picture = RgbaImage {
            width,
            height,
            pixels: [90, 90, 90, 255].repeat((width * height) as usize),
        };
        encode_jpeg(&picture, 80).unwrap()
    }

    // ISO/IEC 14496-12 boxes of a movie: its header stating the length, and in Canon's `CNDA` box
    // the picture stored beside the clip.
    pub(crate) fn movie_with_picture(seconds: u32, picture: &[u8]) -> Vec<u8> {
        let boxed = |kind: &[u8; 4], body: &[u8]| {
            let length = u32::try_from(body.len() + 8).unwrap();
            [&length.to_be_bytes()[..], kind, body].concat()
        };
        let header = [0, 0, 0, 1, seconds].map(u32::to_be_bytes).concat();
        let kept = boxed(b"udta", &boxed(b"CNTH", &boxed(b"CNDA", picture)));
        boxed(b"moov", &[boxed(b"mvhd", &header), kept].concat())
    }

    #[test]
    fn the_picture_of_an_adobe_rgb_clip_is_shown_in_srgb() {
        let folder = tempfile::tempdir().unwrap();
        let picture = std::fs::read(adobe_rgb_photo_in(folder.path()).path()).unwrap();
        let clip = folder.path().join("clip.MOV");
        std::fs::write(&clip, movie_with_picture(1, &picture)).unwrap();

        let (image, colors) = decode_clip_picture(&clip, 64).unwrap();
        let texture = Pixels::new();
        colors.show(&texture, image);

        assert_shows_adobe_rgb_in_srgb(&texture);
    }
}
