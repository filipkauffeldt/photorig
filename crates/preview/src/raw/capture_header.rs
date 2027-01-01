use std::io::{Read, Seek};

use chrono::NaiveDateTime;
use photorig_core::{CameraInfo, Orientation, Rating, ShootingData};

use super::canon_cr3::read_cr3_directories;
use super::framing::may_be_framed;
use super::fujifilm::read_jpeg_range;
use super::heif::read_heif;
use super::in_camera_rating::rating_of_file;
use super::jpeg_markers::open_exif_in_jpeg;
use super::previews::read_jpg_from_raw_tag;
use super::{
    CameraRating, Container, Directories, RawInfo, container_of, describe_capture, read_directories,
};
use crate::Result;
use crate::tiff::{PagedSource, Source, Tiff, none_if_damaged};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaptureHeader {
    pub capture_time: Option<NaiveDateTime>,
    pub camera: CameraInfo,
    pub orientation: Orientation,
    pub shooting: ShootingData,
    pub in_camera_rating: Option<Rating>,
    pub may_be_framed: bool,
}

impl CaptureHeader {
    pub fn from_reader(reader: &mut (impl Read + Seek)) -> Result<Self> {
        let source = &mut PagedSource::new(reader)?;
        match container_of(source)? {
            Container::CanonCr3 => {
                let directories = read_cr3_directories(source)?;
                described(source, &directories)
            }
            Container::FujifilmRaf => {
                let jpeg = read_jpeg_range(source)?;
                let exif = read_jpeg_directories(source, jpeg.start, jpeg.end - jpeg.start)?;
                match exif {
                    Some(directories) => described(source, &directories),
                    None => stated_by(source, RawInfo::default(), false),
                }
            }
            Container::Heif => {
                let info = read_heif(source)?;
                stated_by(source, info, false)
            }
            Container::Tiff => {
                let header = Tiff::open(source, 0)?;
                let directories = read_directories(source, header)?;
                described(source, &directories)
            }
        }
    }
}

fn described(source: &mut impl Source, directories: &Directories) -> Result<CaptureHeader> {
    let info = describe_capture(source, directories)?;
    let info = match read_capture_in_jpg_from_raw(source, directories)? {
        Some(embedded) => info.with_gaps_filled_from(embedded),
        None => info,
    };
    let may_be_framed = may_be_framed(source, directories)?;
    stated_by(source, info, may_be_framed)
}

fn stated_by(
    source: &mut impl Source,
    info: RawInfo,
    may_be_framed: bool,
) -> Result<CaptureHeader> {
    let rating = none_if_damaged(rating_of_file(source))?;
    Ok(CaptureHeader {
        capture_time: info.capture_time,
        camera: info.camera,
        orientation: info.orientation,
        shooting: info.shooting,
        in_camera_rating: rating.and_then(CameraRating::mark),
        may_be_framed,
    })
}

fn read_capture_in_jpg_from_raw(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<RawInfo>> {
    let Some(jpeg) = read_jpg_from_raw_tag(source, directories)? else {
        return Ok(None);
    };
    let Some(embedded) = read_jpeg_directories(source, jpeg.file_offset, jpeg.byte_length)? else {
        return Ok(None);
    };
    none_if_damaged(describe_capture(source, &embedded))
}

fn read_jpeg_directories(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<Option<Directories>> {
    let exif_header = none_if_damaged(open_exif_in_jpeg(source, jpeg_start, byte_length))?;
    match exif_header.flatten() {
        Some(exif_header) => none_if_damaged(read_directories(source, exif_header)),
        None => Ok(None),
    }
}
