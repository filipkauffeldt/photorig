use std::ops::Range;

use super::super::canon_cr3::read_canon_movie_thumbnail;
use super::super::iso_boxes::{IsoBox, find, read_children};
use super::super::previews::{
    STANDARD_JPEG_TAGS, jpeg_preview_spanning, read_jpeg_preview_at,
    sort_smallest_first_without_duplicates,
};
use super::super::{Preview, PreviewKind, read_directories};
use super::makers::{descend, fujifilm_tags_header, read_user_data};
use crate::Result;
use crate::tiff::{Source, none_if_damaged};

// A camera's 1920x1080 preview is about half a megabyte.
const MOST_PICTURE_BYTES: u64 = 8 << 20;

// https://exiftool.org/TagNames/Nikon.html#NCDT: each box holds one JPEG.
const NIKON_BOX: &str = "NCDT";
const NIKON_PICTURE_BOXES: [(&str, PreviewKind); 3] = [
    ("NCTH", PreviewKind::ThumbnailBox),
    ("NCM1", PreviewKind::PreviewBox),
    ("NCVW", PreviewKind::PreviewBox),
];

// https://exiftool.org/TagNames/Canon.html#UserData: the thumbnail with its EXIF.
const CANON_THUMBNAIL_PATH: [&str; 2] = ["CNTH", "CNDA"];

// https://exiftool.org/TagNames/Panasonic.html#PANA: the thumbnail starts at 0x5c in a field of
// this length, which it need not fill. A DMC-GH4 writes it at 0x74 instead.
const PANASONIC_BOX: &str = "PANA";
const PANASONIC_THUMBNAIL_POSITIONS: [u64; 2] = [0x5c, 0x74];
const PANASONIC_THUMBNAIL_FIELD_BYTES: u64 = 16 * 1024;

#[derive(Clone, Copy)]
enum Keeper {
    Nikon,
    CanonUserData,
    CanonMetadata,
    Fujifilm,
    Panasonic,
}

const EVERY_KEEPER: [Keeper; 5] = [
    Keeper::Nikon,
    Keeper::CanonUserData,
    Keeper::CanonMetadata,
    Keeper::Fujifilm,
    Keeper::Panasonic,
];

/// The JPEGs stored beside the clip, smallest first. A damaged one is left out.
pub(super) fn find_movie_pictures(
    source: &mut impl Source,
    movie: &[IsoBox],
) -> Result<Vec<Preview>> {
    let user_data = none_if_damaged(read_user_data(source, movie))?.unwrap_or_default();
    let mut pictures = Vec::new();
    for keeper in EVERY_KEEPER {
        let found = match keeper {
            Keeper::Nikon => read_nikon_pictures(source, &user_data),
            Keeper::CanonUserData => read_canon_thumbnail(source, &user_data),
            Keeper::CanonMetadata => read_canon_movie_thumbnail(source, movie).map(Vec::from_iter),
            Keeper::Fujifilm => read_fujifilm_thumbnail(source, &user_data),
            Keeper::Panasonic => read_panasonic_thumbnail(source, &user_data),
        };
        pictures.extend(none_if_damaged(found)?.into_iter().flatten());
    }
    pictures.retain(|picture| picture.byte_length <= MOST_PICTURE_BYTES);
    sort_smallest_first_without_duplicates(&mut pictures);
    Ok(pictures)
}

fn read_nikon_pictures(source: &mut impl Source, user_data: &[IsoBox]) -> Result<Vec<Preview>> {
    let Some(nikon) = find(user_data, NIKON_BOX) else {
        return Ok(Vec::new());
    };
    let boxes = read_children(source, nikon.body.clone())?;
    let mut pictures = Vec::new();
    for (name, kind) in NIKON_PICTURE_BOXES {
        if let Some(holder) = find(&boxes, name) {
            pictures.extend(jpeg_in(source, kind, holder.body.clone())?);
        }
    }
    Ok(pictures)
}

fn read_canon_thumbnail(source: &mut impl Source, user_data: &[IsoBox]) -> Result<Vec<Preview>> {
    let Some(thumbnail) = descend(source, user_data, &CANON_THUMBNAIL_PATH)? else {
        return Ok(Vec::new());
    };
    let picture = jpeg_in(source, PreviewKind::ThumbnailBox, thumbnail)?;
    Ok(Vec::from_iter(picture))
}

fn read_fujifilm_thumbnail(source: &mut impl Source, user_data: &[IsoBox]) -> Result<Vec<Preview>> {
    let Some(header) = fujifilm_tags_header(user_data) else {
        return Ok(Vec::new());
    };
    let directories = read_directories(source, header)?;
    let picture = read_jpeg_preview_at(
        source,
        header.tiff,
        &directories.main_ifd,
        PreviewKind::ThumbnailBox,
        STANDARD_JPEG_TAGS,
    )?;
    Ok(Vec::from_iter(picture))
}

fn read_panasonic_thumbnail(
    source: &mut impl Source,
    user_data: &[IsoBox],
) -> Result<Vec<Preview>> {
    let Some(panasonic) = find(user_data, PANASONIC_BOX) else {
        return Ok(Vec::new());
    };
    for position in PANASONIC_THUMBNAIL_POSITIONS {
        if !panasonic.holds(position, 0) {
            continue;
        }
        let start = panasonic.body.start + position;
        let end = panasonic
            .body
            .end
            .min(start.saturating_add(PANASONIC_THUMBNAIL_FIELD_BYTES));
        if let Some(picture) = jpeg_in(source, PreviewKind::ThumbnailBox, start..end)? {
            return Ok(vec![picture]);
        }
    }
    Ok(Vec::new())
}

fn jpeg_in(
    source: &mut impl Source,
    kind: PreviewKind,
    bytes: Range<u64>,
) -> Result<Option<Preview>> {
    jpeg_preview_spanning(source, kind, bytes.start, bytes.end - bytes.start)
}
