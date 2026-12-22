use std::io::{Read, Seek};
use std::ops::Range;

use photorig_core::Rating;

use super::canon_cr3::locate_xmp_box;
use super::fujifilm::read_jpeg_range;
use super::jpeg_markers::{find_xmp_in_jpeg, open_exif_in_jpeg, starts_a_jpeg};
use super::maker_note::VendorNote;
use super::{Container, container_of, read_directories, tag};
use crate::Result;
use crate::tiff::{PagedSource, Source, Tiff, TiffHeader};

const MAX_XMP_PACKET_LENGTH: u64 = 256 * 1024;
const RATING_PROPERTY: &str = "xmp:Rating";
// https://exiftool.org/TagNames/FujiFilm.html: the X-T1, X-T2 and X-T3 write no XMP packet.
const FUJIFILM_RATING: u16 = 0x1431;
const FEWEST_STARS: u8 = 1;
const MOST_STARS: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraRating {
    Stars(Rating),
    /// The file states a rating outside 1 to 5: unrated or rejected.
    NoStars,
    /// The file holds no rating where this reader looks.
    NotStated,
}

impl CameraRating {
    pub(super) fn stars(self) -> Option<Rating> {
        match self {
            Self::Stars(rating) => Some(rating),
            Self::NoStars | Self::NotStated => None,
        }
    }
}

/// Reads a raw or a JPEG. An error means the rating cannot be told.
pub fn read_camera_rating(reader: &mut (impl Read + Seek)) -> Result<CameraRating> {
    rating_of_file(&mut PagedSource::new(reader)?)
}

pub(super) fn rating_of_file(source: &mut impl Source) -> Result<CameraRating> {
    match container_of(source)? {
        Container::CanonCr3 => {
            let packet = locate_xmp_box(source)?;
            rating_in_xmp(source, packet)
        }
        Container::FujifilmRaf => {
            let jpeg = read_jpeg_range(source)?;
            rating_in_jpeg(source, jpeg.start, jpeg.end - jpeg.start)
        }
        Container::Tiff if starts_a_jpeg(source)? => {
            rating_in_jpeg(source, 0, source.byte_length())
        }
        Container::Tiff => {
            let header = Tiff::open(source, 0)?;
            rating_in_tiff(source, header)
        }
    }
}

fn rating_in_jpeg(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<CameraRating> {
    let packet = find_xmp_in_jpeg(source, jpeg_start, byte_length)?;
    let from_xmp = rating_in_xmp(source, packet)?;
    if from_xmp != CameraRating::NotStated {
        return Ok(from_xmp);
    }
    match open_exif_in_jpeg(source, jpeg_start, byte_length)? {
        Some(header) => rating_in_tiff(source, header),
        None => Ok(CameraRating::NotStated),
    }
}

fn rating_in_tiff(source: &mut impl Source, header: TiffHeader) -> Result<CameraRating> {
    let directories = read_directories(source, header)?;
    let packet = directories.main_ifd.entry(tag::XMP_PACKET).map(|entry| {
        entry.value_position..entry.value_position.saturating_add(entry.byte_length())
    });
    let from_xmp = rating_in_xmp(source, packet)?;
    if from_xmp != CameraRating::NotStated {
        return Ok(from_xmp);
    }
    rating_in_fujifilm_note(source, directories.vendor_note.as_ref())
}

fn rating_in_xmp(source: &mut impl Source, packet: Option<Range<u64>>) -> Result<CameraRating> {
    let Some(packet) = packet else {
        return Ok(CameraRating::NotStated);
    };
    let packet_length = (packet.end - packet.start).min(MAX_XMP_PACKET_LENGTH);
    let mut packet_bytes = vec![0; packet_length as usize];
    source.read_at(packet.start, &mut packet_bytes)?;
    Ok(rating_in_packet(&String::from_utf8_lossy(&packet_bytes)))
}

fn rating_in_fujifilm_note(
    source: &mut impl Source,
    vendor_note: Option<&VendorNote>,
) -> Result<CameraRating> {
    let Some(VendorNote::Fujifilm(note)) = vendor_note else {
        return Ok(CameraRating::NotStated);
    };
    let stars = note
        .tiff
        .first_unsigned_value(source, &note.ifd, FUJIFILM_RATING)?;
    Ok(stars.map_or(CameraRating::NotStated, |stars| {
        camera_rating(i64::from(stars))
    }))
}

fn rating_in_packet(packet: &str) -> CameraRating {
    stated_value(packet)
        .and_then(|value| value.trim().parse().ok())
        .map_or(CameraRating::NotStated, camera_rating)
}

fn stated_value(packet: &str) -> Option<&str> {
    let after_property = packet.split_once(RATING_PROPERTY)?.1.trim_start();
    match after_property.strip_prefix('>') {
        Some(element_content) => element_content.split('<').next(),
        None => attribute_value(after_property),
    }
}

fn attribute_value(text_after_name: &str) -> Option<&str> {
    let after_equals = text_after_name.strip_prefix('=')?.trim_start();
    let quote = after_equals
        .chars()
        .next()
        .filter(|quote| matches!(quote, '"' | '\''))?;
    after_equals[quote.len_utf8()..].split(quote).next()
}

fn camera_rating(stars: i64) -> CameraRating {
    match u8::try_from(stars) {
        Ok(stars) if (FEWEST_STARS..=MOST_STARS).contains(&stars) => {
            CameraRating::Stars(Rating(stars))
        }
        _ => CameraRating::NoStars,
    }
}
