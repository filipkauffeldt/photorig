use std::io::{Read, Seek};
use std::ops::Range;

use photorig_core::Rating;

use super::canon_cr3::locate_xmp_box;
use super::fujifilm::read_jpeg_range;
use super::heif::locate_xmp_item;
use super::jpeg_markers::{find_xmp_in_jpeg, open_exif_in_jpeg, starts_a_jpeg};
use super::maker_note::VendorNote;
use super::{Container, container_of, read_directories, tag};
use crate::Result;
use crate::tiff::{PagedSource, Source, Tiff, TiffHeader};

const MAX_XMP_PACKET_LENGTH: u64 = 256 * 1024;
const RATING_PROPERTY: &str = "xmp:Rating";
// A packet cut short or overwritten may have lost its rating, so only a whole one speaks by omission.
const END_OF_XMP_PROPERTIES: &str = "</rdf:RDF>";
// https://exiftool.org/TagNames/FujiFilm.html: the X-T1, X-T2 and X-T3 write no XMP packet.
const FUJIFILM_RATING: u16 = 0x1431;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraRating {
    /// 1 to 5 stars, or rejected.
    Marked(Rating),
    /// Unrated: a rating that marks nothing, or an XMP packet that names none.
    Unrated,
    /// No XMP packet and no maker note rating, or a rating that cannot be parsed.
    NotStated,
}

#[derive(Debug, Clone, Copy)]
enum XmpRating {
    Stated(CameraRating),
    Unparsable,
    Omitted,
    NoPacket,
}

impl XmpRating {
    // Where the packet states nothing, whatever else the file holds speaks before its silence does.
    fn or_else(
        self,
        read_elsewhere: impl FnOnce() -> Result<CameraRating>,
    ) -> Result<CameraRating> {
        if let Self::Stated(rating) = self {
            return Ok(rating);
        }
        Ok(match (read_elsewhere()?, self) {
            (CameraRating::NotStated, Self::Omitted) => CameraRating::Unrated,
            (elsewhere, _) => elsewhere,
        })
    }
}

impl CameraRating {
    pub(super) fn mark(self) -> Option<Rating> {
        match self {
            Self::Marked(rating) => Some(rating),
            Self::Unrated | Self::NotStated => None,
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
            rating_in_xmp(source, packet)?.or_else(|| Ok(CameraRating::NotStated))
        }
        Container::FujifilmRaf => {
            let jpeg = read_jpeg_range(source)?;
            rating_in_jpeg(source, jpeg.start, jpeg.end - jpeg.start)
        }
        Container::Heif => {
            let packet = locate_xmp_item(source)?;
            rating_in_xmp(source, packet)?.or_else(|| Ok(CameraRating::NotStated))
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
    rating_in_xmp(source, packet)?.or_else(|| {
        match open_exif_in_jpeg(source, jpeg_start, byte_length)? {
            Some(header) => rating_in_tiff(source, header),
            None => Ok(CameraRating::NotStated),
        }
    })
}

fn rating_in_tiff(source: &mut impl Source, header: TiffHeader) -> Result<CameraRating> {
    let directories = read_directories(source, header)?;
    let packet = directories.main_ifd.entry(tag::XMP_PACKET).map(|entry| {
        entry.value_position..entry.value_position.saturating_add(entry.byte_length())
    });
    rating_in_xmp(source, packet)?
        .or_else(|| rating_in_fujifilm_note(source, directories.vendor_note.as_ref()))
}

fn rating_in_xmp(source: &mut impl Source, packet: Option<Range<u64>>) -> Result<XmpRating> {
    let Some(packet) = packet else {
        return Ok(XmpRating::NoPacket);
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

fn rating_in_packet(packet: &str) -> XmpRating {
    if !packet.contains(RATING_PROPERTY) {
        return match packet.contains(END_OF_XMP_PROPERTIES) {
            true => XmpRating::Omitted,
            false => XmpRating::NoPacket,
        };
    }
    stated_value(packet)
        .and_then(|value| value.trim().parse().ok())
        .map_or(XmpRating::Unparsable, |stars| {
            XmpRating::Stated(camera_rating(stars))
        })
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

fn camera_rating(stated: i64) -> CameraRating {
    match i8::try_from(stated).map(Rating::try_from) {
        Ok(Ok(rating)) if rating != Rating::default() => CameraRating::Marked(rating),
        _ => CameraRating::Unrated,
    }
}
