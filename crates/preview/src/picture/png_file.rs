use std::borrow::Cow;
use std::io::{BufRead, Seek, SeekFrom};

use png::{ColorType, Info, Transformations};

use super::reduce::{Reducer, Reduction};
use super::{
    Alpha, Color, PictureHeader, PixelLayout, Reduced, facts_in_exif, fill, flatten_on_white,
};
use crate::decode::reject_oversized_image;
use crate::{Error, Result};

// ITU-T H.273 transfer characteristics: SMPTE ST 2084 (PQ) and ARIB STD-B67 (HLG).
const HDR_TRANSFER_FUNCTIONS: [u8; 2] = [16, 18];
// ITU-T H.273 colour primaries: BT.709, which sRGB uses, and "unspecified".
const SRGB_PRIMARIES: [u8; 2] = [1, 2];
// PNG stores gamma times 100000.
const LINEAR_GAMMA: u32 = 100_000;

// PNG §5: the signature, then chunks of a length, a type, the data and a 4-byte CRC.
const SIGNATURE_BYTES: u64 = 8;
const CRC_BYTES: i64 = 4;
// An EXIF block is some kilobytes; this leaves room for a large embedded thumbnail.
const MAX_EXIF_BYTES: u32 = 16 << 20;

pub(super) fn read_header(mut reader: impl BufRead + Seek) -> Result<PictureHeader> {
    let decoder = png::Decoder::new(&mut reader);
    let png_reader = decoder.read_info().map_err(decode_failure)?;
    let info = png_reader.info();
    let size = info.size();
    let icc_profile = info.icc_profile.clone().map(Cow::into_owned);
    let exif_before_the_pixels = info.exif_metadata.clone().map(Cow::into_owned);
    drop(png_reader);
    let exif = match exif_before_the_pixels {
        Some(exif) => Some(exif),
        None => find_chunk(&mut reader, *b"eXIf")?,
    };
    Ok(PictureHeader {
        size,
        icc_profile,
        exif: facts_in_exif(exif.as_deref()),
    })
}

// The `png` crate reads every pixel to reach a chunk after them; this steps over them.
fn find_chunk(reader: &mut (impl BufRead + Seek), wanted: [u8; 4]) -> Result<Option<Vec<u8>>> {
    reader.seek(SeekFrom::Start(SIGNATURE_BYTES))?;
    loop {
        let mut length = [0; 4];
        let mut kind = [0; 4];
        // A file that ends early has no such chunk.
        if reader.read_exact(&mut length).is_err() || reader.read_exact(&mut kind).is_err() {
            return Ok(None);
        }
        let length = u32::from_be_bytes(length);
        if kind == wanted && length <= MAX_EXIF_BYTES {
            let mut data = vec![0; length as usize];
            return Ok(fill(reader, &mut data).ok().map(|()| data));
        }
        if kind == *b"IEND" {
            return Ok(None);
        }
        reader.seek_relative(i64::from(length) + CRC_BYTES)?;
    }
}

pub(super) fn decode(reader: impl BufRead + Seek, long_edge: Option<u32>) -> Result<Reduced> {
    let mut decoder = png::Decoder::new(reader);
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(decode_failure)?;
    reject_unshowable_color(reader.info())?;
    let (width, height) = reader.info().size();
    let reduction = Reduction::to_fit(width as usize, height as usize, long_edge)?;
    let layout = layout_of(reader.output_color_type().0)?;
    let samples = match reader.info().interlaced {
        true => reduce_whole_frame(&mut reader, layout, reduction),
        false => reduce_row_by_row(&mut reader, layout, reduction),
    }?;
    // The EXIF chunk may follow the pixels; damage after them costs only that.
    let _ = reader.finish();
    let info = reader.info();
    Ok(Reduced {
        width: reduction.reduced_width(),
        height: reduction.reduced_height(),
        color: layout.color,
        samples,
        icc_profile: info.icc_profile.clone().map(Cow::into_owned),
        orientation: facts_in_exif(info.exif_metadata.as_deref()).orientation,
    })
}

fn reject_unshowable_color(info: &Info) -> Result<()> {
    if let Some(code_points) = info.coding_independent_code_points {
        if HDR_TRANSFER_FUNCTIONS.contains(&code_points.transfer_function) {
            return Err(Error::Unsupported("its colours are HDR (PQ or HLG)"));
        }
        if !SRGB_PRIMARIES.contains(&code_points.color_primaries) && info.icc_profile.is_none() {
            return Err(Error::Unsupported(
                "it has wide-gamut colours without a color profile",
            ));
        }
    }
    let described = info.icc_profile.is_some() || info.srgb.is_some();
    let linear = info
        .gama_chunk
        .is_some_and(|gamma| gamma.into_scaled() == LINEAR_GAMMA);
    if linear && !described {
        return Err(Error::Unsupported(
            "it stores linear light without a color profile",
        ));
    }
    Ok(())
}

fn layout_of(output: ColorType) -> Result<PixelLayout> {
    let (color, alpha, samples_per_pixel) = match output {
        ColorType::Grayscale => (Color::Gray, Alpha::Absent, 1),
        ColorType::GrayscaleAlpha => (Color::Gray, Alpha::Straight, 2),
        ColorType::Rgb => (Color::Rgb, Alpha::Absent, 3),
        ColorType::Rgba => (Color::Rgb, Alpha::Straight, 4),
        ColorType::Indexed => return Err(Error::Corrupt("the palette is missing")),
    };
    Ok(PixelLayout {
        color,
        alpha,
        samples_per_pixel,
    })
}

fn reduce_row_by_row(
    reader: &mut png::Reader<impl BufRead + Seek>,
    layout: PixelLayout,
    reduction: Reduction,
) -> Result<Vec<u8>> {
    let mut reducer = Reducer::new(reduction, layout.color.channels());
    let mut flattened = Vec::new();
    while let Some(row) = reader.next_row().map_err(decode_failure)? {
        flatten_on_white(row.data(), layout, &mut flattened);
        reducer.push_row(&flattened);
    }
    reducer.finish()
}

// Adam7 passes fill the picture out of order, so it has to be held whole.
fn reduce_whole_frame(
    reader: &mut png::Reader<impl BufRead + Seek>,
    layout: PixelLayout,
    reduction: Reduction,
) -> Result<Vec<u8>> {
    let (width, height) = (reduction.source_width, reduction.source_height);
    reject_oversized_image(width, height)
        .map_err(|_| Error::PictureInOnePiece { width, height })?;
    let mut frame = vec![0; width * height * layout.samples_per_pixel];
    reader.next_frame(&mut frame).map_err(decode_failure)?;
    let mut reducer = Reducer::new(reduction, layout.color.channels());
    let mut flattened = Vec::new();
    for row in frame.chunks_exact(width * layout.samples_per_pixel) {
        flatten_on_white(row, layout, &mut flattened);
        reducer.push_row(&flattened);
    }
    reducer.finish()
}

fn decode_failure(failure: png::DecodingError) -> Error {
    Error::Decode(failure.to_string())
}
