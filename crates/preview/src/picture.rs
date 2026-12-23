mod png_file;
mod psd_file;
mod reduce;
mod tiff_file;

#[cfg(test)]
mod tests;

use std::io::{BufRead, BufReader, ErrorKind, Read, Seek};

use photorig_core::Orientation;

use crate::decode::resize_to_optional_edge;
use crate::{Error, RawInfo, Result, RgbaImage};

const ENDS_EARLY: Error = Error::Corrupt("the file ends early");

/// The picture of a TIFF, PNG or Photoshop file.
#[derive(Debug)]
pub struct Picture {
    /// As stored: `orientation` says which way up to show them, and `icc_profile` what their
    /// colours mean. A grey file gives equal red, green and blue, and its profile is a grey one.
    pub pixels: RgbaImage,
    pub icc_profile: Option<Vec<u8>>,
    pub orientation: Orientation,
}

/// Decodes a TIFF, PNG or Photoshop (PSD, PSB) file, no larger than `long_edge` or, without one,
/// no larger than the largest JPEG PhotoRig opens. Transparency is shown on white.
pub fn decode_picture(reader: impl Read + Seek, long_edge: Option<u32>) -> Result<Picture> {
    let mut reader = BufReader::new(reader);
    let format = sniff_format(&mut reader)?;
    let reduced = match format {
        Format::Tiff => tiff_file::decode(reader, long_edge),
        Format::Png => png_file::decode(reader, long_edge),
        Format::Photoshop => psd_file::decode(reader, long_edge),
    }?;
    into_picture(reduced, long_edge)
}

/// What a TIFF, PNG or Photoshop file says about its picture, read without decoding it.
#[derive(Debug)]
pub struct PictureHeader {
    /// The width and height as stored, which a decoded [`Picture`] may be smaller than.
    pub size: (u32, u32),
    pub icc_profile: Option<Vec<u8>>,
    /// The capture time, camera, orientation and shooting data of its EXIF.
    pub exif: RawInfo,
}

pub fn read_picture_header(reader: impl Read + Seek) -> Result<PictureHeader> {
    let mut reader = BufReader::new(reader);
    match sniff_format(&mut reader)? {
        Format::Tiff => tiff_file::read_header(reader),
        Format::Png => png_file::read_header(reader),
        Format::Photoshop => psd_file::read_header(reader),
    }
}

enum Format {
    Tiff,
    Png,
    Photoshop,
}

fn sniff_format(reader: &mut (impl BufRead + Seek)) -> Result<Format> {
    let start = reader.fill_buf()?;
    let format = match start {
        // TIFF 6.0 §2: the byte order, then 42, where BigTIFF has 43.
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Format::Tiff,
        [b'I', b'I', 43, 0, ..] | [b'M', b'M', 0, 43, ..] => {
            return Err(Error::Unsupported("it is a BigTIFF"));
        }
        [0x89, b'P', b'N', b'G', ..] => Format::Png,
        [b'8', b'B', b'P', b'S', ..] => Format::Photoshop,
        _ => return Err(Error::UnknownPicture),
    };
    Ok(format)
}

struct Reduced {
    width: usize,
    height: usize,
    color: Color,
    samples: Vec<u8>,
    icc_profile: Option<Vec<u8>>,
    orientation: Orientation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Color {
    Gray,
    Rgb,
}

impl Color {
    fn channels(self) -> usize {
        match self {
            Color::Gray => 1,
            Color::Rgb => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Alpha {
    Absent,
    Straight,
    Premultiplied,
}

// The samples of one decoded pixel: its colour channels, then any alpha.
#[derive(Debug, Clone, Copy)]
struct PixelLayout {
    color: Color,
    alpha: Alpha,
    samples_per_pixel: usize,
}

// White, as Photoshop itself stores the merged picture of a transparent file.
fn flatten_on_white(row: &[u8], layout: PixelLayout, flattened: &mut Vec<u8>) {
    let channels = layout.color.channels();
    debug_assert!(
        layout.samples_per_pixel >= channels + usize::from(layout.alpha != Alpha::Absent),
        "a pixel holds its colour and any alpha"
    );
    flattened.clear();
    for pixel in row.chunks_exact(layout.samples_per_pixel) {
        let color = &pixel[..channels];
        match layout.alpha {
            Alpha::Absent => flattened.extend_from_slice(color),
            Alpha::Straight => {
                let alpha = u32::from(pixel[channels]);
                flattened.extend(color.iter().map(|&sample| {
                    ((u32::from(sample) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
                }));
            }
            Alpha::Premultiplied => {
                let background = 255 - pixel[channels];
                flattened.extend(
                    color
                        .iter()
                        .map(|&sample| sample.saturating_add(background)),
                );
            }
        }
    }
}

fn fill(reader: &mut impl Read, bytes: &mut [u8]) -> Result<()> {
    reader
        .read_exact(bytes)
        .map_err(|failure| match failure.kind() {
            ErrorKind::UnexpectedEof => ENDS_EARLY,
            ErrorKind::InvalidData | ErrorKind::InvalidInput => {
                Error::Corrupt("its packed data is broken")
            }
            _ => Error::Io(failure),
        })
}

// PackBits, as PSD and TIFF use it: a count byte, then either that many plus one literal bytes,
// or one byte to repeat.
fn unpack_packbits_row(packed: &mut impl Read, row: &mut [u8]) -> Result<()> {
    const PAST_THE_ROW: Error = Error::Corrupt("a packed row is longer than the picture is wide");
    let mut written = 0;
    while written < row.len() {
        let mut count = [0];
        fill(packed, &mut count)?;
        match count[0] as i8 {
            0.. => {
                let length = usize::from(count[0]) + 1;
                let literal = row.get_mut(written..written + length).ok_or(PAST_THE_ROW)?;
                fill(packed, literal)?;
                written += length;
            }
            i8::MIN => {}
            negative => {
                let length = usize::from(negative.unsigned_abs()) + 1;
                let mut repeated = [0];
                fill(packed, &mut repeated)?;
                row.get_mut(written..written + length)
                    .ok_or(PAST_THE_ROW)?
                    .fill(repeated[0]);
                written += length;
            }
        }
    }
    Ok(())
}

fn eight_bits_of(sample: u16) -> u8 {
    // 65535 maps to 255, rounding to the nearest.
    ((u32::from(sample) * 255 + 32_895) >> 16) as u8
}

// Damaged EXIF says nothing, and the picture is shown as stored.
fn facts_in_exif(exif: Option<&[u8]>) -> RawInfo {
    exif.and_then(|exif| RawInfo::from_bytes(exif).ok())
        .unwrap_or_default()
}

fn into_picture(reduced: Reduced, long_edge: Option<u32>) -> Result<Picture> {
    let image = RgbaImage {
        width: reduced.width as u32,
        height: reduced.height as u32,
        pixels: opaque_rgba(reduced.samples, reduced.color),
    };
    Ok(Picture {
        pixels: resize_to_optional_edge(image, long_edge)?,
        icc_profile: reduced.icc_profile,
        orientation: reduced.orientation,
    })
}

fn opaque_rgba(samples: Vec<u8>, color: Color) -> Vec<u8> {
    match color {
        Color::Gray => samples
            .iter()
            .flat_map(|&gray| [gray, gray, gray, u8::MAX])
            .collect(),
        Color::Rgb => {
            let (pixels, _) = samples.as_chunks::<3>();
            pixels
                .iter()
                .flat_map(|&[red, green, blue]| [red, green, blue, u8::MAX])
                .collect()
        }
    }
}
