use std::io::{Read, Seek};
use std::ops::Range;
use std::time::Duration;

use chrono::{Local, NaiveDate, NaiveDateTime, TimeDelta, TimeZone};
use photorig_core::CameraInfo;

use super::canon_cr3::read_canon_movie;
use super::iso_boxes::{IsoBox, find, read_children};
use crate::Result;
use crate::tiff::{PagedSource, Source, none_if_damaged};

// ISO/IEC 14496-12, 8.2: the movie box and its header.
const MOVIE_BOX: &str = "moov";
const MOVIE_HEADER_BOX: &str = "mvhd";
const WIDE_MOVIE_HEADER_VERSION: u8 = 1;
const CREATION_TIME_POSITION: u64 = 4;
const TIMESCALE_POSITION: u64 = 12;
const DURATION_POSITION: u64 = 16;
const WIDE_TIMESCALE_POSITION: u64 = 20;
const WIDE_DURATION_POSITION: u64 = 24;
// ISO/IEC 14496-12, 4.2: movie times count seconds from this day.
const MOVIE_EPOCH: (i32, u32, u32) = (1904, 1, 1);

// https://exiftool.org/TagNames/Nikon.html#NCTG: the box and its tag numbers.
const NIKON_TAGS_PATH: [&str; 3] = ["udta", "NCDT", "NCTG"];
const NIKON_MAKE: u32 = 0x0001;
const NIKON_MODEL: u32 = 0x0002;
const NIKON_CREATE_DATE: u32 = 0x0011;
const NIKON_DATE_TIME_ORIGINAL: u32 = 0x0012;
// An NCTG record is a u32 tag, a u16 EXIF format and a u16 count, then the values.
const NIKON_RECORD_HEADER_BYTES: usize = 8;
const EXIF_ASCII_FORMAT: u16 = 2;
// The text tags read here come first, and the whole box of a real clip is a few kilobytes.
const MOST_NIKON_TAG_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MovieInfo {
    pub duration: Option<Duration>,
    /// The camera's own clock, where a maker's tag states it.
    pub camera_time: Option<NaiveDateTime>,
    /// The movie header's time, which the standard states in UTC.
    pub utc_time: Option<NaiveDateTime>,
    pub camera: CameraInfo,
}

impl MovieInfo {
    /// Reads box headers and the few boxes holding facts, never the media. A file that is not an
    /// ISO movie, or a damaged one, gives whatever could be read.
    pub fn from_reader<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        let mut source = PagedSource::new(reader)?;
        Ok(none_if_damaged(read_movie(&mut source))?.unwrap_or_default())
    }

    /// The camera's clock where it is stated, else the header's time on this computer's clock.
    pub fn capture_time(&self) -> Option<NaiveDateTime> {
        self.camera_time.or_else(|| {
            self.utc_time
                .map(|utc| Local.from_utc_datetime(&utc).naive_local())
        })
    }
}

fn read_movie(source: &mut impl Source) -> Result<MovieInfo> {
    let top_level = read_children(source, 0..source.byte_length())?;
    let Some(movie_box) = find(&top_level, MOVIE_BOX) else {
        return Ok(MovieInfo::default());
    };
    let movie = read_children(source, movie_box.body.clone())?;
    let mut info = none_if_damaged(read_movie_header(source, &movie))?.unwrap_or_default();
    if let Some(canon) = none_if_damaged(read_canon_movie(source, &movie))?.flatten() {
        info.camera_time = canon.capture_time;
        info.camera = canon.camera;
    }
    if let Some(nikon) = none_if_damaged(read_nikon_tags(source, &movie))?.flatten() {
        info.camera_time = nikon.camera_time;
        info.camera = nikon.camera;
    }
    Ok(info)
}

fn read_movie_header(source: &mut impl Source, movie: &[IsoBox]) -> Result<MovieInfo> {
    let Some(header) = find(movie, MOVIE_HEADER_BOX) else {
        return Ok(MovieInfo::default());
    };
    let [version, ..] = header.read_u32(source, 0)?.to_be_bytes();
    let (created, timescale, length) = match version {
        WIDE_MOVIE_HEADER_VERSION => (
            header.read_u64(source, CREATION_TIME_POSITION)?,
            header.read_u32(source, WIDE_TIMESCALE_POSITION)?,
            Some(header.read_u64(source, WIDE_DURATION_POSITION)?)
                .filter(|&length| length != u64::MAX),
        ),
        _ => (
            u64::from(header.read_u32(source, CREATION_TIME_POSITION)?),
            header.read_u32(source, TIMESCALE_POSITION)?,
            Some(header.read_u32(source, DURATION_POSITION)?)
                .filter(|&length| length != u32::MAX)
                .map(u64::from),
        ),
    };
    Ok(MovieInfo {
        duration: length.and_then(|length| duration_of(length, timescale)),
        utc_time: time_since_movie_epoch(created),
        ..MovieInfo::default()
    })
}

fn duration_of(length: u64, timescale: u32) -> Option<Duration> {
    let per_second = u64::from(timescale);
    let seconds = length.checked_div(per_second)?;
    let nanoseconds = (length % per_second) * 1_000_000_000 / per_second;
    Some(Duration::new(seconds, u32::try_from(nanoseconds).ok()?))
}

fn time_since_movie_epoch(seconds: u64) -> Option<NaiveDateTime> {
    // Zero is what a camera without a clock writes.
    let seconds = i64::try_from(seconds).ok().filter(|&seconds| seconds > 0)?;
    let (year, month, day) = MOVIE_EPOCH;
    NaiveDate::from_ymd_opt(year, month, day)?
        .and_hms_opt(0, 0, 0)?
        .checked_add_signed(TimeDelta::try_seconds(seconds)?)
}

fn read_nikon_tags(source: &mut impl Source, movie: &[IsoBox]) -> Result<Option<MovieInfo>> {
    let Some(tags) = descend(source, movie, &NIKON_TAGS_PATH)? else {
        return Ok(None);
    };
    let records = read_up_to(source, tags, MOST_NIKON_TAG_BYTES)?;
    let text_of = |wanted: u32| nikon_text(&records, wanted);
    Ok(Some(MovieInfo {
        camera_time: text_of(NIKON_DATE_TIME_ORIGINAL)
            .or_else(|| text_of(NIKON_CREATE_DATE))
            .and_then(|text| NaiveDateTime::parse_from_str(&text, "%Y:%m:%d %H:%M:%S").ok()),
        camera: CameraInfo {
            model: text_of(NIKON_MODEL).or_else(|| text_of(NIKON_MAKE)),
            serial: None,
        },
        ..MovieInfo::default()
    }))
}

fn descend(
    source: &mut impl Source,
    boxes: &[IsoBox],
    path: &[&str],
) -> Result<Option<Range<u64>>> {
    let mut level = boxes.to_vec();
    let mut body = None;
    for kind in path {
        let Some(found) = find(&level, kind) else {
            return Ok(None);
        };
        body = Some(found.body.clone());
        level = read_children(source, found.body.clone())?;
    }
    Ok(body)
}

fn read_up_to(source: &mut impl Source, body: Range<u64>, most_bytes: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![0; (body.end - body.start).min(most_bytes) as usize];
    source.read_at(body.start, &mut bytes)?;
    Ok(bytes)
}

fn nikon_text(mut records: &[u8], wanted: u32) -> Option<String> {
    while let Some((header, rest)) = records.split_at_checked(NIKON_RECORD_HEADER_BYTES) {
        let [a, b, c, d, format_high, format_low, count_high, count_low] =
            header.try_into().expect("a record header is eight bytes");
        let tag = u32::from_be_bytes([a, b, c, d]);
        let format = u16::from_be_bytes([format_high, format_low]);
        let count = usize::from(u16::from_be_bytes([count_high, count_low]));
        let (value, following) = rest.split_at_checked(count * exif_format_bytes(format)?)?;
        if tag == wanted && format == EXIF_ASCII_FORMAT {
            let text = value.split(|&byte| byte == 0).next().unwrap_or_default();
            let text = String::from_utf8_lossy(text).trim().to_owned();
            return Some(text).filter(|text| !text.is_empty());
        }
        records = following;
    }
    None
}

// TIFF 6.0 section 2 and EXIF: the size of one value of each format.
fn exif_format_bytes(format: u16) -> Option<usize> {
    match format {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}
