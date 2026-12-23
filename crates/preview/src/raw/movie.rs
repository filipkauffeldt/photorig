mod makers;
mod pictures;
mod track;

use std::io::{Read, Seek};
use std::time::Duration;

use chrono::{Local, NaiveDate, NaiveDateTime, TimeDelta, TimeZone};
use photorig_core::{CameraInfo, Orientation};

use self::makers::read_maker_facts;
use self::pictures::find_movie_pictures;
use self::track::read_video_track;
use super::Preview;
use super::iso_boxes::{IsoBox, find, read_children};
use crate::decode::{crop_to_shape, size_cropped_to_shape};
use crate::tiff::{PagedSource, Source, none_if_damaged};
use crate::{Result, RgbaImage, decode_jpeg, orient};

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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MovieInfo {
    pub duration: Option<Duration>,
    /// The camera's own clock, where a maker's tag states it.
    pub camera_time: Option<NaiveDateTime>,
    /// The movie header's time, which the standard states in UTC.
    pub utc_time: Option<NaiveDateTime>,
    pub camera: CameraInfo,
    /// The size the video track is shown at, before it is turned. The stored frames of an
    /// anamorphic clip differ from it.
    pub frame_size: Option<(u32, u32)>,
    /// How the video track is turned for showing.
    pub rotation: Orientation,
    /// The JPEGs the camera stored beside the clip, smallest first.
    pub pictures: Vec<Preview>,
}

impl MovieInfo {
    /// Reads box headers and the few boxes holding facts, never the media. A file that is not an
    /// ISO movie, or a damaged one, gives whatever could be read.
    pub fn from_reader<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        let mut source = PagedSource::new(reader)?;
        Ok(none_if_damaged(read_movie(&mut source))?.unwrap_or_default())
    }

    /// The smallest picture whose long edge covers `long_edge`, else the largest.
    pub fn picture_for(&self, long_edge: u32) -> Option<&Preview> {
        self.pictures
            .iter()
            .find(|picture| picture.long_edge() >= long_edge)
            .or_else(|| self.pictures.last())
    }

    /// The size [`upright_picture`](Self::upright_picture) gives at full size.
    pub fn upright_size(&self, picture: &Preview) -> (u32, u32) {
        let stored = (picture.width, picture.height);
        let (shape, turn) = self.shape_and_turn_of(stored);
        let (width, height) = match shape {
            Some(shape) => size_cropped_to_shape(stored, shape),
            None => stored,
        };
        match turn.swaps_dimensions() {
            true => (height, width),
            false => (width, height),
        }
    }

    /// Decodes a stored picture as the clip is shown: without the bars that fill it out to
    /// another shape than the clip's, and the same way up.
    pub fn upright_picture(
        &self,
        picture_bytes: &[u8],
        max_edge: Option<u32>,
    ) -> Result<RgbaImage> {
        let stored = decode_jpeg(picture_bytes, max_edge)?;
        let (shape, turn) = self.shape_and_turn_of((stored.width, stored.height));
        let without_bars = match shape {
            Some(shape) => crop_to_shape(stored, shape),
            None => stored,
        };
        Ok(orient(without_bars, turn))
    }

    // What a stored picture is cut to, then turned by. One taller than wide, beside landscape
    // frames shown on their side, can only have been stored upright.
    fn shape_and_turn_of(&self, (width, height): (u32, u32)) -> (Option<(u32, u32)>, Orientation) {
        match self.frame_size {
            Some((frame_width, frame_height))
                if self.rotation.swaps_dimensions()
                    && frame_width > frame_height
                    && height > width =>
            {
                (Some((frame_height, frame_width)), Orientation::Normal)
            }
            shape => (shape, self.rotation),
        }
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
    if let Some(stated) = read_maker_facts(source, &top_level, &movie, info.utc_time)? {
        info.camera_time = stated.camera_time;
        info.camera = stated.camera;
    }
    if let Some(track) = none_if_damaged(read_video_track(source, &movie))?.flatten() {
        info.frame_size = track.frame_size;
        info.rotation = track.rotation;
    }
    info.pictures = find_movie_pictures(source, &movie)?;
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
