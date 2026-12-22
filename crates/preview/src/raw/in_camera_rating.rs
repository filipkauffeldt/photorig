use std::ops::Range;

use photorig_core::Rating;

use super::maker_note::VendorNote;
use super::{Directories, tag};
use crate::Result;
use crate::tiff::{Source, none_if_damaged};

const MAX_XMP_PACKET_LENGTH: u64 = 256 * 1024;
const RATING_PROPERTY: &str = "xmp:Rating";
// https://exiftool.org/TagNames/FujiFilm.html: the X-T1, X-T2 and X-T3 write no XMP packet.
const FUJIFILM_RATING: u16 = 0x1431;
const FEWEST_STARS: u8 = 1;
const MOST_STARS: u8 = 5;

pub(super) fn read_directory_rating(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<Rating>> {
    let xmp_packet = directories.main_ifd.entry(tag::XMP_PACKET).map(|entry| {
        entry.value_position..entry.value_position.saturating_add(entry.byte_length())
    });
    match read_xmp_rating(source, xmp_packet)? {
        Some(rating) => Ok(Some(rating)),
        None => read_fujifilm_note_rating(source, directories.vendor_note.as_ref()),
    }
}

pub(super) fn read_xmp_rating(
    source: &mut impl Source,
    packet: Option<Range<u64>>,
) -> Result<Option<Rating>> {
    let Some(packet) = packet else {
        return Ok(None);
    };
    let packet_length = (packet.end - packet.start).min(MAX_XMP_PACKET_LENGTH);
    let mut packet_bytes = vec![0; packet_length as usize];
    let read = none_if_damaged(source.read_at(packet.start, &mut packet_bytes))?;
    Ok(read.and_then(|()| rating_in_packet(&String::from_utf8_lossy(&packet_bytes))))
}

fn read_fujifilm_note_rating(
    source: &mut impl Source,
    vendor_note: Option<&VendorNote>,
) -> Result<Option<Rating>> {
    let Some(VendorNote::Fujifilm(note)) = vendor_note else {
        return Ok(None);
    };
    let stars = note
        .tiff
        .first_unsigned_value(source, &note.ifd, FUJIFILM_RATING)?;
    Ok(stars.and_then(star_rating))
}

fn rating_in_packet(packet: &str) -> Option<Rating> {
    let after_property = packet.split_once(RATING_PROPERTY)?.1.trim_start();
    let value = match after_property.strip_prefix('>') {
        Some(element_content) => element_content.split('<').next()?,
        None => attribute_value(after_property)?,
    };
    star_rating(value.trim().parse().ok()?)
}

fn attribute_value(text_after_name: &str) -> Option<&str> {
    let after_equals = text_after_name.strip_prefix('=')?.trim_start();
    let quote = after_equals
        .chars()
        .next()
        .filter(|quote| matches!(quote, '"' | '\''))?;
    after_equals[quote.len_utf8()..].split(quote).next()
}

fn star_rating(stars: u32) -> Option<Rating> {
    let stars = u8::try_from(stars).ok()?;
    (FEWEST_STARS..=MOST_STARS)
        .contains(&stars)
        .then_some(Rating(stars))
}
