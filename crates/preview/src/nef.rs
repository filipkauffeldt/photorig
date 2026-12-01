//! Finds the capture facts and embedded images in a NEF.
//!
//! Nothing here depends on where a particular camera puts things. We walk every IFD
//! reachable from the header (the next-IFD chain and SubIFDs, nested or not), then Exif,
//! then the Nikon MakerNote, and classify the images found by their actual pixel size.
//!
//! The MakerNote is `Nikon\0`, four version bytes, then a complete TIFF header of its own
//! with its own byte order; offsets inside it are relative to that header.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use cull_core::{CameraInfo, ImageRecord, Orientation};

use crate::tiff::{Ifd, PagedSource, SliceSource, Source, Tiff, lenient};
use crate::{Error, Result, RgbaImage, decode_jpeg, orient, resize_to_fit};

mod tag {
    pub const IMAGE_WIDTH: u16 = 0x0100;
    pub const IMAGE_HEIGHT: u16 = 0x0101;
    pub const BITS_PER_SAMPLE: u16 = 0x0102;
    pub const COMPRESSION: u16 = 0x0103;
    pub const PHOTOMETRIC: u16 = 0x0106;
    pub const MODEL: u16 = 0x0110;
    pub const STRIP_OFFSETS: u16 = 0x0111;
    pub const ORIENTATION: u16 = 0x0112;
    pub const SAMPLES_PER_PIXEL: u16 = 0x0115;
    pub const STRIP_BYTE_COUNTS: u16 = 0x0117;
    pub const SUB_IFDS: u16 = 0x014A;
    pub const JPEG_OFFSET: u16 = 0x0201;
    pub const JPEG_LENGTH: u16 = 0x0202;
    pub const EXIF_IFD: u16 = 0x8769;
    pub const DATE_TIME_ORIGINAL: u16 = 0x9003;
    pub const MAKER_NOTE: u16 = 0x927C;
    pub const SUBSEC_TIME_ORIGINAL: u16 = 0x9291;
    pub const BODY_SERIAL: u16 = 0xA431;
    pub const NIKON_SERIAL: u16 = 0x001D;
    pub const NIKON_PREVIEW_IFD: u16 = 0x0011;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    /// IFD0 or an IFD chained to it: the tiny thumbnail on current bodies.
    Ifd,
    /// A SubIFD: the full-size `JpgFromRaw`, and on newer bodies a mid-size JPEG too.
    SubIfd,
    /// The Nikon MakerNote's PreviewIFD.
    MakerNote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewFormat {
    Jpeg,
    /// Uncompressed 8-bit RGB (the IFD0 thumbnail).
    Rgb8,
}

/// One embedded image: where it is, how big, and in what form. Pixels are stored as the
/// sensor saw them; apply [`NefInfo::orientation`] after decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preview {
    pub kind: PreviewKind,
    pub format: PreviewFormat,
    /// Absolute position in the file.
    pub offset: u64,
    pub len: u64,
    pub width: u32,
    pub height: u32,
}

impl Preview {
    pub fn long_edge(&self) -> u32 {
        self.width.max(self.height)
    }

    /// Borrow the image's bytes from the whole file in memory.
    pub fn slice<'a>(&self, file: &'a [u8]) -> Result<&'a [u8]> {
        let start = usize::try_from(self.offset).ok();
        let end = self
            .offset
            .checked_add(self.len)
            .and_then(|e| usize::try_from(e).ok());
        start
            .zip(end)
            .and_then(|(s, e)| file.get(s..e))
            .ok_or(Error::Corrupt("preview lies outside the file"))
    }

    /// Read just this image's bytes from the file.
    pub fn read(&self, reader: &mut (impl Read + Seek)) -> Result<Vec<u8>> {
        reader.seek(SeekFrom::Start(self.offset))?;
        // Sized up front, but not trusting a length far beyond any real preview.
        let mut data = Vec::with_capacity(self.len.min(32 << 20) as usize);
        reader.take(self.len).read_to_end(&mut data)?;
        if data.len() as u64 != self.len {
            return Err(Error::Corrupt("preview is truncated"));
        }
        Ok(data)
    }

    /// Decode these bytes to RGBA, no larger than `max_edge`, without rotating.
    pub fn decode(&self, data: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
        match self.format {
            PreviewFormat::Jpeg => decode_jpeg(data, max_edge),
            PreviewFormat::Rgb8 => {
                let pixels = (self.width as usize) * (self.height as usize);
                if data.len() < pixels * 3 {
                    return Err(Error::Corrupt("thumbnail is truncated"));
                }
                let rgba = data[..pixels * 3]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|&[r, g, b]| [r, g, b, 255])
                    .collect();
                let img = RgbaImage {
                    width: self.width,
                    height: self.height,
                    pixels: rgba,
                };
                match max_edge {
                    Some(edge) => resize_to_fit(img, edge),
                    None => Ok(img),
                }
            }
        }
    }
}

/// What the header of a NEF says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NefInfo {
    /// `DateTimeOriginal` plus `SubSecTimeOriginal`, camera-local.
    pub capture_time: Option<NaiveDateTime>,
    pub camera: CameraInfo,
    pub orientation: Orientation,
    /// Every embedded image, smallest first.
    pub previews: Vec<Preview>,
}

impl NefInfo {
    /// Parse a whole file held in memory. Only the header is touched.
    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        parse(&mut SliceSource(data))
    }

    /// Parse from a seekable reader, reading only the pages the header lives in.
    pub fn from_reader(reader: &mut (impl Read + Seek)) -> Result<Self> {
        parse(&mut PagedSource::new(reader)?)
    }

    /// The cheapest image that still fills `long_edge` pixels: the smallest JPEG at least
    /// that big, else the largest JPEG, else the uncompressed thumbnail.
    pub fn preview_for(&self, long_edge: u32) -> Option<&Preview> {
        let jpegs = || {
            self.previews
                .iter()
                .filter(|p| p.format == PreviewFormat::Jpeg)
        };
        jpegs()
            .find(|p| p.long_edge() >= long_edge)
            .or_else(|| jpegs().next_back())
            .or_else(|| self.previews.last())
    }

    /// The largest embedded JPEG (`JpgFromRaw` on a healthy file), for 100% view.
    pub fn full_jpeg(&self) -> Option<&Preview> {
        self.preview_for(u32::MAX)
            .filter(|p| p.format == PreviewFormat::Jpeg)
    }

    /// Fill the fields of a record that come from the file's own header.
    pub fn apply_to(&self, record: &mut ImageRecord) {
        record.capture_time = self.capture_time;
        record.camera = self.camera.clone();
        record.orientation = self.orientation;
    }
}

/// An open NEF whose header has been parsed.
#[derive(Debug)]
pub struct NefFile {
    file: File,
    pub info: NefInfo,
}

impl NefFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut file = File::open(path)?;
        let info = NefInfo::from_reader(&mut file)?;
        Ok(Self { file, info })
    }

    pub fn read(&mut self, preview: &Preview) -> Result<Vec<u8>> {
        preview.read(&mut self.file)
    }

    /// Upright RGBA with the longest edge at most `long_edge`. Falls back to the next best
    /// embedded image when one turns out to be damaged.
    pub fn render(&mut self, long_edge: u32) -> Result<RgbaImage> {
        let file = &mut self.file;
        render_with(&self.info, long_edge, |p| {
            let data = p.read(file)?;
            p.decode(&data, Some(long_edge))
        })
    }
}

/// [`NefFile::render`] for a file already in memory.
pub fn render_from_bytes(info: &NefInfo, file: &[u8], long_edge: u32) -> Result<RgbaImage> {
    render_with(info, long_edge, |p| {
        p.decode(p.slice(file)?, Some(long_edge))
    })
}

fn render_with(
    info: &NefInfo,
    long_edge: u32,
    mut decode: impl FnMut(&Preview) -> Result<RgbaImage>,
) -> Result<RgbaImage> {
    let best = *info.preview_for(long_edge).ok_or(Error::NoPreview)?;
    let mut result = decode(&best);
    // Largest first: quality matters more than speed once something is broken.
    for other in info.previews.iter().rev().filter(|p| **p != best) {
        if result.is_ok() {
            break;
        }
        result = decode(other).or(result);
    }
    result.map(|img| orient(img, info.orientation))
}

/// Bounds on the walk, so a looping or hostile file cannot keep us busy.
const MAX_IFDS: usize = 32;

fn parse(src: &mut impl Source) -> Result<NefInfo> {
    let (tiff, first) = Tiff::open(src, 0)?;
    let mut info = NefInfo::default();
    let mut seen = HashSet::new();

    let ifd0 = tiff.ifd(src, first)?;
    seen.insert(first);
    info.camera.model = tiff.text(src, &ifd0, tag::MODEL)?;
    if let Some(v) = tiff.uint(src, &ifd0, tag::ORIENTATION)? {
        info.orientation = Orientation::from_exif(u16::try_from(v).unwrap_or(1));
    }

    let exif = match tiff.uint(src, &ifd0, tag::EXIF_IFD)? {
        Some(at) => lenient(tiff.ifd(src, at))?,
        None => None,
    };
    if let Some(exif) = &exif {
        parse_exif(src, tiff, exif, &mut info)?;
    }
    if info.capture_time.is_none() {
        info.capture_time = tiff
            .text(src, &ifd0, tag::DATE_TIME_ORIGINAL)?
            .and_then(|t| parse_capture_time(&t, None));
    }

    // Walk the IFD tree for embedded images.
    let mut queue = Vec::new();
    queue_children(src, tiff, &ifd0, PreviewKind::Ifd, &mut queue)?;
    add_images(src, tiff, &ifd0, PreviewKind::Ifd, &mut info.previews)?;
    while let Some((offset, kind)) = queue.pop() {
        if seen.len() >= MAX_IFDS || !seen.insert(offset) {
            continue;
        }
        let Some(ifd) = lenient(tiff.ifd(src, offset))? else {
            continue;
        };
        queue_children(src, tiff, &ifd, kind, &mut queue)?;
        add_images(src, tiff, &ifd, kind, &mut info.previews)?;
    }

    info.previews.sort_by_key(|p| (p.long_edge(), p.len));
    info.previews.dedup_by_key(|p| p.offset);
    Ok(info)
}

fn queue_children(
    src: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
    queue: &mut Vec<(u32, PreviewKind)>,
) -> Result<()> {
    if ifd.next != 0 {
        queue.push((ifd.next, kind));
    }
    if let Some(entry) = ifd.get(tag::SUB_IFDS)
        && let Some(offsets) = lenient(tiff.uints(src, entry))?
    {
        queue.extend(offsets.into_iter().map(|o| (o, PreviewKind::SubIfd)));
    }
    Ok(())
}

fn parse_exif(src: &mut impl Source, tiff: Tiff, exif: &Ifd, info: &mut NefInfo) -> Result<()> {
    let subsec = tiff.text(src, exif, tag::SUBSEC_TIME_ORIGINAL)?;
    info.capture_time = tiff
        .text(src, exif, tag::DATE_TIME_ORIGINAL)?
        .and_then(|t| parse_capture_time(&t, subsec.as_deref()));
    info.camera.serial = tiff.text(src, exif, tag::BODY_SERIAL)?;
    if let Some(note) = exif.get(tag::MAKER_NOTE) {
        let at = note.value_at;
        lenient(parse_maker_note(src, at, info))?;
    }
    Ok(())
}

fn parse_maker_note(src: &mut impl Source, at: u64, info: &mut NefInfo) -> Result<()> {
    let mut magic = [0; 6];
    src.read_at(at, &mut magic)?;
    if &magic != b"Nikon\0" {
        return Ok(());
    }
    let (tiff, first) = Tiff::open(src, at + 10)?;
    let ifd = tiff.ifd(src, first)?;
    if info.camera.serial.is_none() {
        info.camera.serial = tiff.text(src, &ifd, tag::NIKON_SERIAL)?;
    }
    if let Some(offset) = tiff.uint(src, &ifd, tag::NIKON_PREVIEW_IFD)? {
        let preview = tiff.ifd(src, offset)?;
        add_images(
            src,
            tiff,
            &preview,
            PreviewKind::MakerNote,
            &mut info.previews,
        )?;
    }
    Ok(())
}

/// Add whatever viewable image this IFD describes.
fn add_images(
    src: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    kind: PreviewKind,
    out: &mut Vec<Preview>,
) -> Result<()> {
    // A JPEG stream given by the offset/length pair.
    let offset = tiff.uint(src, ifd, tag::JPEG_OFFSET)?;
    let len = tiff.uint(src, ifd, tag::JPEG_LENGTH)?;
    if let (Some(offset), Some(len)) = (offset, len) {
        let offset = tiff.base + u64::from(offset);
        let len = u64::from(len);
        if src.contains(offset, len)
            && let Some((width, height)) = lenient(jpeg_dimensions(src, offset, len))?
        {
            out.push(Preview {
                kind,
                format: PreviewFormat::Jpeg,
                offset,
                len,
                width,
                height,
            });
        }
    }

    // An uncompressed RGB thumbnail stored as a single strip.
    if tiff.uint(src, ifd, tag::COMPRESSION)? != Some(1)
        || tiff.uint(src, ifd, tag::PHOTOMETRIC)? != Some(2)
        || tiff.uint(src, ifd, tag::SAMPLES_PER_PIXEL)? != Some(3)
        || tiff.uint(src, ifd, tag::BITS_PER_SAMPLE)? != Some(8)
        || ifd.get(tag::STRIP_OFFSETS).map(|e| e.byte_len()) > Some(4)
    {
        return Ok(());
    }
    let (Some(width), Some(height), Some(offset), Some(len)) = (
        tiff.uint(src, ifd, tag::IMAGE_WIDTH)?,
        tiff.uint(src, ifd, tag::IMAGE_HEIGHT)?,
        tiff.uint(src, ifd, tag::STRIP_OFFSETS)?,
        tiff.uint(src, ifd, tag::STRIP_BYTE_COUNTS)?,
    ) else {
        return Ok(());
    };
    let offset = tiff.base + u64::from(offset);
    let len = u64::from(len);
    let needed = u64::from(width) * u64::from(height) * 3;
    if needed > 0 && needed <= len && src.contains(offset, len) {
        out.push(Preview {
            kind,
            format: PreviewFormat::Rgb8,
            offset,
            len,
            width,
            height,
        });
    }
    Ok(())
}

/// Read the frame size from a JPEG's segment headers. Rejects anything but baseline,
/// extended and progressive frames: lossless JPEG is sensor data, not a preview.
fn jpeg_dimensions(src: &mut impl Source, start: u64, len: u64) -> Result<(u32, u32)> {
    const BAD: Error = Error::Corrupt("not a viewable JPEG");
    let end = start + len;
    let mut head = [0; 2];
    src.read_at(start, &mut head)?;
    if head != [0xFF, 0xD8] {
        return Err(BAD);
    }
    let mut pos = start + 2;
    while pos + 4 <= end {
        let mut seg = [0; 4];
        src.read_at(pos, &mut seg)?;
        let [ff, marker, hi, lo] = seg;
        if ff != 0xFF {
            return Err(BAD);
        }
        match marker {
            0xFF => pos += 1, // fill byte
            0xC0..=0xC2 => {
                let mut frame = [0; 5];
                src.read_at(pos + 4, &mut frame)?;
                let height = u32::from(u16::from_be_bytes([frame[1], frame[2]]));
                let width = u32::from(u16::from_be_bytes([frame[3], frame[4]]));
                return if width > 0 && height > 0 {
                    Ok((width, height))
                } else {
                    Err(BAD)
                };
            }
            // Start of scan or end of image before any frame header.
            0xDA | 0xD9 => return Err(BAD),
            _ => pos += 2 + u64::from(u16::from_be_bytes([hi, lo])),
        }
    }
    Err(BAD)
}

/// `"2026:10:03 18:13:16"` plus the sub-second digits (`"31"` means 0.31 s).
/// Cameras with an unset clock write blanks or zeros, which give `None`.
fn parse_capture_time(text: &str, subsec: Option<&str>) -> Option<NaiveDateTime> {
    let mut parts = text.split([':', ' ']).map(|p| p.trim().parse::<u32>().ok());
    let mut next = || parts.next().flatten();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);

    let digits: String = subsec
        .unwrap_or("")
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .take(9)
        .collect();
    let nanos: u32 = format!("{digits:0<9}").parse().ok()?;

    let date = NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)?;
    let time = NaiveTime::from_hms_nano_opt(hour, minute, second, nanos)?;
    Some(date.and_time(time))
}

#[cfg(test)]
mod tests;
