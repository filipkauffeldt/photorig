use photorig_core::Rating;

use crate::Result;
use crate::raw::tag;
use crate::tiff::{Ifd, Source, none_if_damaged};

const MAX_XMP_PACKET_LENGTH: u64 = 256 * 1024;
const RATING_PROPERTY: &str = "xmp:Rating";
const FEWEST_STARS: u8 = 1;
const MOST_STARS: u8 = 5;

pub(in crate::raw) fn read_in_camera_rating(
    source: &mut impl Source,
    main_ifd: &Ifd,
) -> Result<Option<Rating>> {
    let packet = read_xmp_packet(source, main_ifd)?;
    Ok(packet.and_then(|packet| rating_in_packet(&packet)))
}

fn read_xmp_packet(source: &mut impl Source, main_ifd: &Ifd) -> Result<Option<String>> {
    let Some(entry) = main_ifd.entry(tag::XMP_PACKET) else {
        return Ok(None);
    };
    let packet_length = entry.byte_length().min(MAX_XMP_PACKET_LENGTH);
    let mut packet_bytes = vec![0; packet_length as usize];
    let read = none_if_damaged(source.read_at(entry.value_position, &mut packet_bytes))?;
    Ok(read.map(|()| String::from_utf8_lossy(&packet_bytes).into_owned()))
}

fn rating_in_packet(packet: &str) -> Option<Rating> {
    let after_property = packet.split_once(RATING_PROPERTY)?.1.trim_start();
    let value = match after_property.strip_prefix('>') {
        Some(element_content) => element_content.split('<').next()?,
        None => attribute_value(after_property)?,
    };
    star_rating(value)
}

fn attribute_value(text_after_name: &str) -> Option<&str> {
    let after_equals = text_after_name.strip_prefix('=')?.trim_start();
    let quote = after_equals
        .chars()
        .next()
        .filter(|quote| matches!(quote, '"' | '\''))?;
    after_equals[quote.len_utf8()..].split(quote).next()
}

fn star_rating(text: &str) -> Option<Rating> {
    let stars: u8 = text.trim().parse().ok()?;
    (FEWEST_STARS..=MOST_STARS)
        .contains(&stars)
        .then_some(Rating(stars))
}
