use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use chrono::NaiveDateTime;
use photorig_core::{CameraInfo, GpsFix, ImageRecord, Orientation, Rating, ShootingData};

use crate::decode::{crop_to_shape, resize_to_optional_edge};
use crate::tiff::{
    Ifd, Magic, PagedSource, SliceSource, Source, Tiff, TiffHeader, none_if_damaged,
};
use crate::{Error, Result, RgbaImage, decode_jpeg, decode_jpeg_at_least, orient};

use canon_cr3::{is_canon_cr3, read_canon_cr3};
use capture_time::{has_capture_subseconds, read_capture_offset, read_capture_time};
use color_space::read_color_space;
use focus::read_focus_points;
use framing::read_framing;
use fujifilm::{is_fujifilm_raf, read_fujifilm_raf};
use gps::read_gps_fix;
use heif::{is_heif, read_heif};
use in_camera_rating::rating_of_file;
use jpeg_markers::{open_exif_in_jpeg, read_jpeg_frame_size};
use maker_note::{MakerNote, VendorNote, read_vendor_note};
use mpf::find_covering_preview;
use pixel_size::{largest_jpeg_size, read_pixel_size};
use previews::read_previews;
use shooting::read_shooting_data;

pub use capture_header::CaptureHeader;
pub use color_space::CameraColorSpace;
pub use data_end::data_end;
pub use focus::{FocusArea, FocusPoints};
pub use framing::Framing;
pub use in_camera_rating::{CameraRating, read_camera_rating};
pub use movie::MovieInfo;

mod canon;
mod canon_cr3;
mod capture_header;
mod capture_time;
mod color_space;
mod data_end;
mod focus;
mod framing;
mod fujifilm;
mod gps;
mod heif;
mod in_camera_rating;
mod iso_boxes;
mod jpeg_markers;
mod maker_note;
mod movie;
mod mpf;
mod nikon;
mod olympus;
mod panasonic;
mod pentax;
mod pixel_size;
mod previews;
mod shooting;
mod sony;

const MAX_PREALLOCATED_PREVIEW_LENGTH: u64 = 32 << 20;
const RGB_CHANNELS: usize = 3;
const OPAQUE_ALPHA: u8 = 255;
const UPRIGHT_ORIENTATION: u16 = 1;
const READABLE_RAW_EXTENSIONS: [&str; 11] = [
    "arw", "cr2", "cr3", "dng", "nef", "nrw", "orf", "pef", "raf", "rw2", "srw",
];

mod tag {
    pub(super) const NEW_SUBFILE_TYPE: u16 = 0x00FE;
    pub(super) const IMAGE_WIDTH: u16 = 0x0100;
    pub(super) const IMAGE_HEIGHT: u16 = 0x0101;
    pub(super) const BITS_PER_SAMPLE: u16 = 0x0102;
    pub(super) const COMPRESSION: u16 = 0x0103;
    pub(super) const PHOTOMETRIC: u16 = 0x0106;
    pub(super) const MAKE: u16 = 0x010F;
    pub(super) const MODEL: u16 = 0x0110;
    pub(super) const STRIP_OFFSETS: u16 = 0x0111;
    pub(super) const ORIENTATION: u16 = 0x0112;
    pub(super) const SAMPLES_PER_PIXEL: u16 = 0x0115;
    pub(super) const STRIP_BYTE_COUNTS: u16 = 0x0117;
    pub(super) const TILE_OFFSETS: u16 = 0x0144;
    pub(super) const TILE_BYTE_COUNTS: u16 = 0x0145;
    pub(super) const SUB_IFDS: u16 = 0x014A;
    pub(super) const XMP_PACKET: u16 = 0x02BC;
    pub(super) const JPEG_OFFSET: u16 = 0x0201;
    pub(super) const JPEG_LENGTH: u16 = 0x0202;
    pub(super) const EXIF_IFD: u16 = 0x8769;
    pub(super) const GPS_IFD: u16 = 0x8825;
    pub(super) const INTEROPERABILITY_IFD: u16 = 0xA005;
    pub(super) const INTEROPERABILITY_INDEX: u16 = 0x0001;
    pub(super) const COLOR_SPACE: u16 = 0xA001;
    pub(super) const DATE_TIME_ORIGINAL: u16 = 0x9003;
    pub(super) const MAKER_NOTE: u16 = 0x927C;
    pub(super) const OFFSET_TIME_ORIGINAL: u16 = 0x9011;
    pub(super) const SUBSEC_TIME_ORIGINAL: u16 = 0x9291;
    pub(super) const PIXEL_X_DIMENSION: u16 = 0xA002;
    pub(super) const PIXEL_Y_DIMENSION: u16 = 0xA003;
    pub(super) const BODY_SERIAL: u16 = 0xA431;
    pub(super) const EXPOSURE_TIME: u16 = 0x829A;
    pub(super) const F_NUMBER: u16 = 0x829D;
    pub(super) const ISO: u16 = 0x8827;
    pub(super) const EXPOSURE_BIAS: u16 = 0x9204;
    pub(super) const FOCAL_LENGTH: u16 = 0x920A;
    pub(super) const LENS_MODEL: u16 = 0xA434;
    // Adobe DNG Specification, under each tag's name
    pub(super) const DNG_VERSION: u16 = 0xC612;
    pub(super) const DEFAULT_SCALE: u16 = 0xC61E;
    pub(super) const DEFAULT_CROP_SIZE: u16 = 0xC620;
    pub(super) const DEFAULT_USER_CROP: u16 = 0xC7B5;
    pub(super) const ACTIVE_AREA: u16 = 0xC68D;
    pub(super) const NIKON_LENS_TYPE: u16 = 0x0083;
    pub(super) const NIKON_LENS_INFO: u16 = 0x0084;
    pub(super) const NIKON_SERIAL: u16 = 0x001D;
    pub(super) const NIKON_COLOR_SPACE: u16 = 0x001E;
    // https://exiftool.org/TagNames/Canon.html#Main
    pub(super) const CANON_COLOR_SPACE: u16 = 0x00B4;
    pub(super) const CANON_TIME_INFO: u16 = 0x0035;
    pub(super) const NIKON_SHUTTER_COUNT: u16 = 0x00A7;
    pub(super) const NIKON_LENS_DATA: u16 = 0x0098;
    pub(super) const NIKON_AF_INFO_2: u16 = 0x00B7;
    pub(super) const NIKON_PREVIEW_IFD: u16 = 0x0011;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    ChainedIfdThumbnail,
    SubIfdPreview,
    MakerNotePreview,
    JpgFromRawTag,
    ThumbnailBox,
    PreviewBox,
    FirstTrack,
    MultiPictureThumbnail,
    RafHeaderJpeg,
    /// A picture's small stored copy, with black bars where its shape is not the picture's.
    LetterboxedStamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewFormat {
    Jpeg,
    UncompressedRgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preview {
    pub kind: PreviewKind,
    pub format: PreviewFormat,
    pub file_offset: u64,
    pub byte_length: u64,
    pub width: u32,
    pub height: u32,
}

impl Preview {
    pub fn long_edge(&self) -> u32 {
        self.width.max(self.height)
    }

    pub fn slice<'a>(&self, file_bytes: &'a [u8]) -> Result<&'a [u8]> {
        self.byte_range()
            .and_then(|byte_range| file_bytes.get(byte_range))
            .ok_or(Error::Corrupt("preview lies outside the file"))
    }

    pub fn read(&self, reader: &mut (impl Read + Seek)) -> Result<Vec<u8>> {
        reader.seek(SeekFrom::Start(self.file_offset))?;
        let preview_bytes = read_at_most(reader, self.byte_length)?;
        if preview_bytes.len() as u64 != self.byte_length {
            return Err(Error::Corrupt("preview is truncated"));
        }
        Ok(preview_bytes)
    }

    pub fn decode(&self, preview_bytes: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
        match self.format {
            PreviewFormat::Jpeg => decode_jpeg(preview_bytes, max_edge),
            PreviewFormat::UncompressedRgb => {
                let full_size_image = self.expand_rgb_to_rgba(preview_bytes)?;
                resize_to_optional_edge(full_size_image, max_edge)
            }
        }
    }

    /// As [`decode_jpeg_at_least`]. An uncompressed preview is decoded at full size.
    pub fn decode_at_least(&self, preview_bytes: &[u8], min_long_edge: u32) -> Result<RgbaImage> {
        match self.format {
            PreviewFormat::Jpeg => decode_jpeg_at_least(preview_bytes, min_long_edge),
            PreviewFormat::UncompressedRgb => self.expand_rgb_to_rgba(preview_bytes),
        }
    }

    fn is_jpeg(&self) -> bool {
        self.format == PreviewFormat::Jpeg
    }

    fn byte_range(&self) -> Option<Range<usize>> {
        let start = usize::try_from(self.file_offset).ok()?;
        let end = self.file_offset.checked_add(self.byte_length)?;
        Some(start..usize::try_from(end).ok()?)
    }

    fn expand_rgb_to_rgba(&self, rgb_bytes: &[u8]) -> Result<RgbaImage> {
        let rgb_length = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixel_count| pixel_count.checked_mul(RGB_CHANNELS))
            .ok_or(Error::Corrupt("thumbnail dimensions overflow"))?;
        let Some(rgb_pixels) = rgb_bytes.get(..rgb_length) else {
            return Err(Error::Corrupt("thumbnail is truncated"));
        };
        let pixels = rgb_pixels
            .as_chunks::<RGB_CHANNELS>()
            .0
            .iter()
            .flat_map(|&[red, green, blue]| [red, green, blue, OPAQUE_ALPHA])
            .collect();
        Ok(RgbaImage {
            width: self.width,
            height: self.height,
            pixels,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawInfo {
    pub capture_time: Option<NaiveDateTime>,
    /// Whether the camera wrote a fraction of the second, which tells "none" from `.00`.
    pub capture_time_has_subseconds: bool,
    pub capture_offset: Option<String>,
    pub gps: Option<GpsFix>,
    pub color_space: Option<CameraColorSpace>,
    pub camera_make: Option<String>,
    pub camera: CameraInfo,
    pub orientation: Orientation,
    pub lens: Option<String>,
    pub shooting: ShootingData,
    pub focus: FocusPoints,
    pub in_camera_rating: Option<Rating>,
    pub pixel_size: Option<(u32, u32)>,
    pub framing: Option<Framing>,
    pub previews: Vec<Preview>,
    /// Set where the file's picture is HEVC, which is not decoded. It then has no previews.
    pub hevc_picture: Option<HevcPicture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcPicture {
    /// A small JPEG copy of the picture, where the file holds one.
    pub stamp: Option<Preview>,
}

impl RawInfo {
    pub fn from_bytes(file_bytes: &[u8]) -> Result<Self> {
        parse_header(&mut SliceSource(file_bytes))
    }

    pub fn from_reader(reader: &mut (impl Read + Seek)) -> Result<Self> {
        parse_header(&mut PagedSource::new(reader)?)
    }

    pub fn preview_for(&self, long_edge: u32) -> Option<&Preview> {
        self.jpeg_previews()
            .find(|preview| preview.long_edge() >= long_edge)
            .or_else(|| self.full_jpeg())
            .or_else(|| self.previews.last())
    }

    pub fn full_jpeg(&self) -> Option<&Preview> {
        self.jpeg_previews().next_back()
    }

    /// [`preview_for`](Self::preview_for), saying why where there is none.
    pub fn require_preview_for(&self, long_edge: u32) -> Result<&Preview> {
        self.preview_for(long_edge)
            .ok_or_else(|| self.missing_preview())
    }

    pub fn missing_preview(&self) -> Error {
        match self.hevc_picture {
            Some(_) => Error::HevcPicture,
            None => Error::NoPreview,
        }
    }

    pub fn apply_to(&self, record: &mut ImageRecord) {
        record.capture_time = self.capture_time;
        record.camera = self.camera.clone();
        record.orientation = self.orientation;
        record.shooting = self.shooting.clone();
        if let Some(rating) = self.in_camera_rating {
            record.rating = rating;
        }
    }

    fn jpeg_previews(&self) -> impl DoubleEndedIterator<Item = &Preview> {
        self.previews.iter().filter(|preview| preview.is_jpeg())
    }

    fn with_gaps_filled_from(self, fallback: RawInfo) -> RawInfo {
        let lens = self.lens.or(fallback.lens);
        RawInfo {
            capture_time: self.capture_time.or(fallback.capture_time),
            capture_time_has_subseconds: match self.capture_time {
                Some(_) => self.capture_time_has_subseconds,
                None => fallback.capture_time_has_subseconds,
            },
            capture_offset: self.capture_offset.or(fallback.capture_offset),
            gps: self.gps.or(fallback.gps),
            color_space: self.color_space.or(fallback.color_space),
            camera_make: self.camera_make.or(fallback.camera_make),
            camera: CameraInfo {
                model: self.camera.model.or(fallback.camera.model),
                serial: self.camera.serial.or(fallback.camera.serial),
            },
            shooting: ShootingData {
                shutter_seconds: self
                    .shooting
                    .shutter_seconds
                    .or(fallback.shooting.shutter_seconds),
                f_number: self.shooting.f_number.or(fallback.shooting.f_number),
                iso: self.shooting.iso.or(fallback.shooting.iso),
                exposure_compensation_stops: self
                    .shooting
                    .exposure_compensation_stops
                    .or(fallback.shooting.exposure_compensation_stops),
                focal_length_millimetres: self
                    .shooting
                    .focal_length_millimetres
                    .or(fallback.shooting.focal_length_millimetres),
                lens: lens.clone(),
            },
            lens,
            ..self
        }
    }
}

#[derive(Debug)]
pub struct RawFile {
    file: File,
    pub info: RawInfo,
}

impl RawFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut file = File::open(path)?;
        let info = RawInfo::from_reader(&mut file)?;
        Ok(Self { file, info })
    }

    pub fn read(&mut self, preview: &Preview) -> Result<Vec<u8>> {
        preview.read(&mut self.file)
    }

    /// For a file whose picture is HEVC this is its stamp, however large a picture is asked for.
    pub fn render(&mut self, long_edge: u32) -> Result<RgbaImage> {
        if let Some(hevc) = self.info.hevc_picture {
            return self.render_stamp(hevc, long_edge);
        }
        let file = &mut self.file;
        let stored_image = decode_best_available_preview(&self.info, long_edge, |preview| {
            let preview_bytes = preview.read(file)?;
            preview.decode(&preview_bytes, Some(long_edge))
        })?;
        Ok(orient(stored_image, self.info.orientation))
    }

    fn render_stamp(&mut self, hevc: HevcPicture, long_edge: u32) -> Result<RgbaImage> {
        let stamp = hevc.stamp.ok_or(Error::HevcPicture)?;
        let bytes = self.read(&stamp)?;
        let letterboxed = stamp.decode(&bytes, Some(long_edge))?;
        let stored_image = match self.info.pixel_size {
            Some(shape) => crop_to_shape(letterboxed, shape),
            None => letterboxed,
        };
        Ok(orient(stored_image, self.info.orientation))
    }
}

pub fn is_readable_raw(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        READABLE_RAW_EXTENSIONS
            .iter()
            .any(|readable| extension.eq_ignore_ascii_case(readable))
    })
}

pub fn jpeg_frame_size(jpeg_bytes: &[u8]) -> Option<(u32, u32)> {
    read_jpeg_frame_size(&mut SliceSource(jpeg_bytes), 0, jpeg_bytes.len() as u64).ok()
}

pub fn jpeg_embedded_preview(
    reader: &mut (impl Read + Seek),
    min_long_edge: u32,
) -> Result<Option<Preview>> {
    let mut source = PagedSource::new(reader)?;
    let preview = none_if_damaged(find_covering_preview(&mut source, min_long_edge))?;
    Ok(preview.flatten())
}

pub fn render_from_bytes(info: &RawInfo, file_bytes: &[u8], long_edge: u32) -> Result<RgbaImage> {
    let stored_image = decode_best_available_preview(info, long_edge, |preview| {
        preview.decode(preview.slice(file_bytes)?, Some(long_edge))
    })?;
    Ok(orient(stored_image, info.orientation))
}

fn decode_best_available_preview(
    info: &RawInfo,
    long_edge: u32,
    mut decode: impl FnMut(&Preview) -> Result<RgbaImage>,
) -> Result<RgbaImage> {
    let preferred = *info.require_preview_for(long_edge)?;
    match decode(&preferred) {
        Ok(decoded_image) => Ok(decoded_image),
        Err(preferred_failure) => info
            .previews
            .iter()
            .rev()
            .filter(|fallback| **fallback != preferred)
            .find_map(|fallback| decode(fallback).ok())
            .ok_or(preferred_failure),
    }
}

fn read_at_most(reader: &mut impl Read, byte_length: u64) -> Result<Vec<u8>> {
    let capacity = byte_length.min(MAX_PREALLOCATED_PREVIEW_LENGTH) as usize;
    let mut read_bytes = Vec::with_capacity(capacity);
    reader.take(byte_length).read_to_end(&mut read_bytes)?;
    Ok(read_bytes)
}

struct ExifDirectory {
    tiff: Tiff,
    ifd: Ifd,
}

struct Directories {
    tiff: Tiff,
    magic: Magic,
    main_ifd_offset: u32,
    main_ifd: Ifd,
    exif: Option<ExifDirectory>,
    vendor_note: Option<VendorNote>,
}

impl Directories {
    fn nikon_note(&self) -> Option<&MakerNote> {
        self.vendor_note.as_ref().and_then(VendorNote::nikon)
    }
}

fn parse_header(source: &mut impl Source) -> Result<RawInfo> {
    let described = match container_of(source)? {
        Container::CanonCr3 => read_canon_cr3(source),
        Container::FujifilmRaf => read_fujifilm_raf(source),
        Container::Heif => read_heif(source),
        Container::Tiff => parse_tiff_based_raw(source),
    }?;
    let rating = none_if_damaged(rating_of_file(source))?;
    Ok(RawInfo {
        in_camera_rating: rating.and_then(CameraRating::mark),
        ..described
    })
}

enum Container {
    CanonCr3,
    FujifilmRaf,
    Heif,
    Tiff,
}

fn container_of(source: &mut impl Source) -> Result<Container> {
    if is_canon_cr3(source)? {
        return Ok(Container::CanonCr3);
    }
    if is_heif(source)? {
        return Ok(Container::Heif);
    }
    Ok(match is_fujifilm_raf(source)? {
        true => Container::FujifilmRaf,
        false => Container::Tiff,
    })
}

fn parse_tiff_based_raw(source: &mut impl Source) -> Result<RawInfo> {
    let file_header = Tiff::open(source, 0)?;
    let info = parse_tiff(source, file_header)?;
    match read_embedded_jpeg_exif(source, &info)? {
        Some(embedded) => Ok(info.with_gaps_filled_from(embedded)),
        None => Ok(info),
    }
}

fn parse_tiff(source: &mut impl Source, header: TiffHeader) -> Result<RawInfo> {
    let directories = read_directories(source, header)?;
    let previews = read_previews(source, &directories)?;
    describe(source, &directories, previews)
}

fn describe(
    source: &mut impl Source,
    directories: &Directories,
    previews: Vec<Preview>,
) -> Result<RawInfo> {
    let capture = describe_capture(source, directories)?;
    Ok(RawInfo {
        focus: read_focus_points(
            source,
            directories.vendor_note.as_ref(),
            capture.camera.model.as_deref(),
            largest_jpeg_size(&previews),
        )?,
        pixel_size: read_pixel_size(source, directories, &previews)?,
        framing: read_framing(source, directories, &previews)?,
        previews,
        ..capture
    })
}

fn describe_capture(source: &mut impl Source, directories: &Directories) -> Result<RawInfo> {
    let camera_make = read_camera_make(source, directories)?;
    let camera = read_camera(source, directories)?;
    let lens = read_lens(source, directories, camera.model.as_deref())?;
    Ok(RawInfo {
        capture_time: read_capture_time(source, directories)?,
        capture_time_has_subseconds: has_capture_subseconds(source, directories)?,
        capture_offset: read_capture_offset(source, directories)?,
        gps: read_gps_fix(source, directories)?,
        color_space: read_color_space(source, directories)?,
        orientation: read_orientation(source, directories)?,
        shooting: read_shooting_data(source, directories, lens.clone())?,
        camera_make,
        camera,
        lens,
        ..RawInfo::default()
    })
}

fn read_directories(source: &mut impl Source, header: TiffHeader) -> Result<Directories> {
    let TiffHeader {
        tiff,
        first_ifd_offset,
        magic,
    } = header;
    let main_ifd = tiff.read_ifd(source, first_ifd_offset)?;
    let exif = read_exif_ifd(source, tiff, &main_ifd)?;
    let camera_make = tiff.read_text(source, &main_ifd, tag::MAKE)?;
    let vendor_note = read_vendor_note(source, exif.as_ref(), camera_make.as_deref())?;
    Ok(Directories {
        tiff,
        magic,
        main_ifd_offset: first_ifd_offset,
        main_ifd,
        exif,
        vendor_note,
    })
}

fn read_exif_ifd(
    source: &mut impl Source,
    tiff: Tiff,
    main_ifd: &Ifd,
) -> Result<Option<ExifDirectory>> {
    let Some(exif_offset) = tiff.first_unsigned_value(source, main_ifd, tag::EXIF_IFD)? else {
        return Ok(None);
    };
    let exif_ifd = none_if_damaged(tiff.read_ifd(source, exif_offset))?;
    Ok(exif_ifd.map(|ifd| ExifDirectory { tiff, ifd }))
}

fn read_embedded_jpeg_exif(source: &mut impl Source, info: &RawInfo) -> Result<Option<RawInfo>> {
    let Some(jpg_from_raw) = info
        .previews
        .iter()
        .find(|preview| preview.kind == PreviewKind::JpgFromRawTag)
    else {
        return Ok(None);
    };
    read_exif_of_jpeg(source, jpg_from_raw.file_offset, jpg_from_raw.byte_length)
}

fn read_exif_of_jpeg(
    source: &mut impl Source,
    jpeg_start: u64,
    byte_length: u64,
) -> Result<Option<RawInfo>> {
    let exif_header = none_if_damaged(open_exif_in_jpeg(source, jpeg_start, byte_length))?;
    match exif_header.flatten() {
        Some(exif_header) => none_if_damaged(parse_tiff(source, exif_header)),
        None => Ok(None),
    }
}

fn read_camera_make(source: &mut impl Source, directories: &Directories) -> Result<Option<String>> {
    directories
        .tiff
        .read_text(source, &directories.main_ifd, tag::MAKE)
}

fn read_camera(source: &mut impl Source, directories: &Directories) -> Result<CameraInfo> {
    let Directories {
        tiff,
        main_ifd,
        exif,
        ..
    } = directories;
    let model = tiff.read_text(source, main_ifd, tag::MODEL)?;
    let exif_serial = match exif {
        Some(exif) => exif.tiff.read_text(source, &exif.ifd, tag::BODY_SERIAL)?,
        None => None,
    };
    let serial = match (exif_serial, directories.nikon_note()) {
        (Some(serial), _) => Some(serial),
        (None, Some(note)) => note.tiff.read_text(source, &note.ifd, tag::NIKON_SERIAL)?,
        (None, None) => None,
    };
    Ok(CameraInfo { model, serial })
}

fn read_lens(
    source: &mut impl Source,
    directories: &Directories,
    camera_model: Option<&str>,
) -> Result<Option<String>> {
    let exif_lens_model = match &directories.exif {
        Some(exif) => exif.tiff.read_text(source, &exif.ifd, tag::LENS_MODEL)?,
        None => None,
    };
    if exif_lens_model.is_some() {
        return Ok(exif_lens_model);
    }
    match &directories.vendor_note {
        Some(VendorNote::Nikon(note)) => nikon::read_lens(source, note, camera_model),
        Some(VendorNote::Panasonic(note)) => panasonic::read_lens(source, note),
        Some(
            VendorNote::Canon(_)
            | VendorNote::Sony(_)
            | VendorNote::Olympus(_)
            | VendorNote::Pentax(_)
            | VendorNote::Fujifilm(_),
        )
        | None => Ok(None),
    }
}

fn read_orientation(source: &mut impl Source, directories: &Directories) -> Result<Orientation> {
    let exif_value =
        directories
            .tiff
            .first_unsigned_value(source, &directories.main_ifd, tag::ORIENTATION)?;
    Ok(exif_value.map_or_else(Orientation::default, |value| {
        Orientation::from_exif(u16::try_from(value).unwrap_or(UPRIGHT_ORIENTATION))
    }))
}

#[cfg(test)]
mod tests;
