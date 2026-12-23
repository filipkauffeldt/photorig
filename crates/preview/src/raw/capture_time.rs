use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

use super::maker_note::VendorNote;
use super::{Directories, tag};
use crate::Result;
use crate::tiff::{Ifd, Source, Tiff, none_if_damaged};

const NANOSECOND_DIGITS: usize = 9;
// CIPA DC-008: OffsetTimeOriginal is "±HH:MM".
const UTC_OFFSET_SIGN_BYTES: usize = 1;
const UTC_OFFSET_FIELD_DIGITS: usize = 2;
// https://exiftool.org/TagNames/Canon.html#TimeInfo: the block's size in bytes, then the zone in
// minutes from UTC with daylight saving already in it, its city (0 for none) and the daylight
// saving, four bytes each.
const CANON_TIME_INFO_BYTES: u32 = 16;
const CANON_NO_TIME_ZONE_CITY: u32 = 0;
const WIDEST_UTC_OFFSET_MINUTES: u32 = 14 * 60;

pub(super) fn read_capture_time(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<NaiveDateTime>> {
    let Directories {
        tiff,
        main_ifd,
        exif,
        ..
    } = directories;
    let exif_capture_time = match exif {
        Some(exif) => read_exif_capture_time(source, exif.tiff, &exif.ifd)?,
        None => None,
    };
    match exif_capture_time {
        Some(capture_time) => Ok(Some(capture_time)),
        None => {
            let date_time = tiff.read_text(source, main_ifd, tag::DATE_TIME_ORIGINAL)?;
            Ok(date_time.and_then(|date_time| parse_capture_time(&date_time, None)))
        }
    }
}

pub(super) fn has_capture_subseconds(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<bool> {
    let Some(exif) = &directories.exif else {
        return Ok(false);
    };
    let subseconds = exif
        .tiff
        .read_text(source, &exif.ifd, tag::SUBSEC_TIME_ORIGINAL)?;
    Ok(subseconds.is_some_and(|digits| digits.bytes().any(|byte| byte.is_ascii_digit())))
}

pub(super) fn read_capture_offset(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<String>> {
    match read_exif_offset(source, directories)? {
        Some(offset) => Ok(Some(offset)),
        None => read_canon_offset(source, directories),
    }
}

fn read_exif_offset(source: &mut impl Source, directories: &Directories) -> Result<Option<String>> {
    let Some(exif) = &directories.exif else {
        return Ok(None);
    };
    let offset = exif
        .tiff
        .read_text(source, &exif.ifd, tag::OFFSET_TIME_ORIGINAL)?;
    Ok(offset.filter(|offset| is_utc_offset(offset)))
}

// Canon DSLRs write no OffsetTimeOriginal; the zone the camera was set to is in its maker note.
fn read_canon_offset(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<String>> {
    let Some(VendorNote::Canon(note)) = &directories.vendor_note else {
        return Ok(None);
    };
    let Some(entry) = note.ifd.entry(tag::CANON_TIME_INFO) else {
        return Ok(None);
    };
    let words = none_if_damaged(note.tiff.read_unsigned_values(source, entry))?;
    Ok(words.and_then(|words| utc_offset_of_canon_time_info(&words)))
}

fn utc_offset_of_canon_time_info(words: &[u32]) -> Option<String> {
    let &[CANON_TIME_INFO_BYTES, zone, city, _] = words else {
        return None;
    };
    // The zone is signed.
    let minutes = zone as i32;
    if city == CANON_NO_TIME_ZONE_CITY || minutes.unsigned_abs() > WIDEST_UTC_OFFSET_MINUTES {
        return None;
    }
    let sign = if minutes < 0 { '-' } else { '+' };
    let (hours, minutes) = (minutes.unsigned_abs() / 60, minutes.unsigned_abs() % 60);
    Some(format!("{sign}{hours:02}:{minutes:02}"))
}

fn is_utc_offset(text: &str) -> bool {
    let Some((sign, clock)) = text.split_at_checked(UTC_OFFSET_SIGN_BYTES) else {
        return false;
    };
    let Some((hours, minutes)) = clock.split_once(':') else {
        return false;
    };
    matches!(sign, "+" | "-")
        && hours.len() == UTC_OFFSET_FIELD_DIGITS
        && minutes.len() == UTC_OFFSET_FIELD_DIGITS
        && hours
            .bytes()
            .chain(minutes.bytes())
            .all(|digit| digit.is_ascii_digit())
}

fn read_exif_capture_time(
    source: &mut impl Source,
    tiff: Tiff,
    exif_ifd: &Ifd,
) -> Result<Option<NaiveDateTime>> {
    let subseconds = tiff.read_text(source, exif_ifd, tag::SUBSEC_TIME_ORIGINAL)?;
    let date_time = tiff.read_text(source, exif_ifd, tag::DATE_TIME_ORIGINAL)?;
    Ok(date_time.and_then(|date_time| parse_capture_time(&date_time, subseconds.as_deref())))
}

fn parse_capture_time(date_time: &str, subseconds: Option<&str>) -> Option<NaiveDateTime> {
    let [year, month, day, hour, minute, second] = parse_date_time_fields(date_time)?;
    let nanoseconds = parse_subseconds_as_nanoseconds(subseconds.unwrap_or(""))?;
    let date = NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)?;
    let time = NaiveTime::from_hms_nano_opt(hour, minute, second, nanoseconds)?;
    Some(date.and_time(time))
}

fn parse_date_time_fields(date_time: &str) -> Option<[u32; 6]> {
    let mut fields = date_time
        .split([':', ' '])
        .map(|field| field.trim().parse::<u32>().ok());
    let mut next_field = || fields.next().flatten();
    Some([
        next_field()?,
        next_field()?,
        next_field()?,
        next_field()?,
        next_field()?,
        next_field()?,
    ])
}

fn parse_subseconds_as_nanoseconds(subseconds: &str) -> Option<u32> {
    let fraction_digits: String = subseconds
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .take(NANOSECOND_DIGITS)
        .collect();
    format!("{fraction_digits:0<width$}", width = NANOSECOND_DIGITS)
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_day_at(millisecond: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 10, 3)
            .and_then(|day| day.and_hms_milli_opt(18, 13, 16, millisecond))
            .expect("the fixture day is a valid date")
    }

    #[test]
    fn keeps_subseconds_and_ignores_unset_camera_clocks() {
        let date_time = "2026:10:03 18:13:16";
        let at_milliseconds = |millisecond| Some(fixture_day_at(millisecond));
        assert_eq!(parse_capture_time(date_time, None), at_milliseconds(0));
        assert_eq!(parse_capture_time(date_time, Some("")), at_milliseconds(0));
        assert_eq!(
            parse_capture_time(date_time, Some("05")),
            at_milliseconds(50)
        );
        assert_eq!(
            parse_capture_time(date_time, Some("7 ")),
            at_milliseconds(700)
        );
        assert_eq!(parse_capture_time("    :  :     :  :  ", Some("31")), None);
        assert_eq!(parse_capture_time("0000:00:00 00:00:00", None), None);
        assert_eq!(parse_capture_time("", None), None);
    }
}
