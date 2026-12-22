//! The `tiff` crate reads the directory; the strips and tiles are unpacked here, a row at a time,
//! so that even a picture stored as one strip is never held whole.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Take};
use std::panic::{AssertUnwindSafe, catch_unwind};

use flate2::read::ZlibDecoder;
use photorig_core::Orientation;
use tiff::decoder::{ChunkType, Decoder, Limits};
use tiff::tags::{ByteOrder, Tag};

use super::reduce::{Reducer, Reduction};
use super::{
    Alpha, Color, PixelLayout, Reduced, eight_bits_of, fill, flatten_on_white, unpack_packbits_row,
};
use crate::decode::MAX_DECODED_BYTES;
use crate::{Error, Result};

// TIFF 6.0 PhotometricInterpretation values; 9 and 10 are from TIFF Tech Note 1 and RFC 2301.
const WHITE_IS_ZERO: u16 = 0;
const BLACK_IS_ZERO: u16 = 1;
const RGB: u16 = 2;
const PALETTE: u16 = 3;
const CMYK: u16 = 5;
const YCBCR: u16 = 6;
const LAB_KINDS: [u16; 3] = [8, 9, 10];
// TIFF 6.0 ExtraSamples, SampleFormat, PlanarConfiguration and Predictor values.
const ASSOCIATED_ALPHA: u16 = 1;
const UNASSOCIATED_ALPHA: u16 = 2;
const UNSIGNED_INTEGER_SAMPLES: u16 = 1;
const FLOATING_POINT_SAMPLES: u16 = 3;
const SEPARATE_PLANES: u16 = 2;
const NO_PREDICTOR: u16 = 1;
const HORIZONTAL_PREDICTOR: u16 = 2;
// TIFF 6.0 Compression values; 7 is from TIFF Tech Note 2, 8 and 32946 from Adobe's notes.
const NOT_COMPRESSED: u16 = 1;
const LZW: u16 = 5;
const JPEG_COMPRESSIONS: [u16; 2] = [6, 7];
const DEFLATE_COMPRESSIONS: [u16; 2] = [8, 32946];
const PACKBITS: u16 = 32773;
// Room for the largest color profiles in use, of a few megabytes.
const MAX_TAG_VALUE_BYTES: usize = 16 << 20;
// As many channels as Photoshop writes.
const MAX_SAMPLES_PER_PIXEL: u16 = 56;
// A row of the widest picture opened, with every channel at 16 bit, takes about half this.
const MAX_STORED_ROW_BYTES: u64 = 64 << 20;

pub(super) fn decode(reader: impl Read + Seek, long_edge: Option<u32>) -> Result<Reduced> {
    let mut decoder = open(reader)?;
    let layout = read_layout(&mut decoder)?;
    let (width, height) = decoder.dimensions().map_err(decode_failure)?;
    let reduction = Reduction::to_fit(width as usize, height as usize, long_edge)?;
    let pieces = read_pieces(&mut decoder, &layout, reduction)?;
    let icc_profile = decoder.get_tag_u8_vec(Tag::IccProfile).ok();
    let orientation = decoder
        .find_tag_unsigned::<u16>(Tag::Orientation)
        .ok()
        .flatten()
        .map_or_else(Default::default, Orientation::from_exif);
    let whole_rows_in_each_piece = pieces.across == 1 && !layout.separate_planes;
    let samples = match whole_rows_in_each_piece {
        true => reduce_piece_by_piece(decoder.inner(), &layout, &pieces, reduction),
        false => reduce_band_by_band(decoder.inner(), &layout, &pieces, reduction),
    }?;
    Ok(Reduced {
        width: reduction.reduced_width(),
        height: reduction.reduced_height(),
        color: layout.color,
        samples,
        icc_profile,
        orientation,
    })
}

fn open<R: Read + Seek>(reader: R) -> Result<Decoder<R>> {
    let mut limits = Limits::default();
    limits.ifd_value_size = MAX_TAG_VALUE_BYTES;
    // The crate's own size arithmetic can overflow on a damaged file.
    let decoder = catch_unwind(AssertUnwindSafe(|| Decoder::new(reader)))
        .map_err(|_| Error::Corrupt("its sizes make no sense"))?
        .map_err(decode_failure)?;
    Ok(decoder.with_limits(limits))
}

#[derive(Clone, Copy)]
enum Compression {
    None,
    Lzw,
    Deflate,
    PackBits,
}

struct Layout {
    color: Color,
    alpha: Alpha,
    /// Samples per pixel of the whole picture, whether or not they are shown.
    stored_samples: usize,
    separate_planes: bool,
    bytes_per_sample: usize,
    compression: Compression,
    predicted: bool,
    big_endian: bool,
    white_is_zero: bool,
}

impl Layout {
    fn kept_samples(&self) -> usize {
        self.color.channels() + usize::from(self.alpha != Alpha::Absent)
    }

    // Where each channel has its own plane, a strip or tile holds one sample per pixel.
    fn piece_samples(&self) -> usize {
        match self.separate_planes {
            true => 1,
            false => self.stored_samples,
        }
    }
}

fn read_layout(decoder: &mut Decoder<impl Read + Seek>) -> Result<Layout> {
    let photometric = first_unsigned(decoder, Tag::PhotometricInterpretation, u16::MAX)?;
    let color = color_of(photometric)?;
    let bytes_per_sample = read_bytes_per_sample(decoder)?;
    reject_other_than_unsigned_samples(decoder)?;
    let compression = read_compression(decoder)?;
    let predicted = match first_unsigned(decoder, Tag::Predictor, NO_PREDICTOR)? {
        NO_PREDICTOR => false,
        HORIZONTAL_PREDICTOR => true,
        _ => return Err(Error::Unsupported("it uses an unknown predictor")),
    };
    let extra_samples = unsigned_tag_values(decoder, Tag::ExtraSamples)?;
    let alpha = match extra_samples.first() {
        Some(&ASSOCIATED_ALPHA) => Alpha::Premultiplied,
        Some(&UNASSOCIATED_ALPHA) => Alpha::Straight,
        _ => Alpha::Absent,
    };
    let stored_samples = first_unsigned(decoder, Tag::SamplesPerPixel, 1)?;
    if stored_samples > MAX_SAMPLES_PER_PIXEL {
        return Err(Error::Unsupported("it has too many channels"));
    }
    let separate_planes = first_unsigned(decoder, Tag::PlanarConfiguration, 1)? == SEPARATE_PLANES;
    let layout = Layout {
        color,
        alpha,
        stored_samples: usize::from(stored_samples),
        separate_planes,
        bytes_per_sample,
        compression,
        predicted,
        big_endian: decoder.byte_order() == ByteOrder::BigEndian,
        white_is_zero: photometric == WHITE_IS_ZERO,
    };
    if layout.stored_samples < layout.kept_samples() {
        return Err(Error::Corrupt("too few samples for its colours"));
    }
    Ok(layout)
}

fn color_of(photometric: u16) -> Result<Color> {
    let color = match photometric {
        WHITE_IS_ZERO | BLACK_IS_ZERO => Color::Gray,
        RGB => Color::Rgb,
        PALETTE => return Err(Error::Unsupported("it is a palette TIFF")),
        CMYK => return Err(Error::Unsupported("it is CMYK")),
        YCBCR => return Err(Error::Unsupported("it is a YCbCr TIFF")),
        lab if LAB_KINDS.contains(&lab) => return Err(Error::Unsupported("it is Lab")),
        _ => return Err(Error::Unsupported("it has an unknown kind of colour")),
    };
    Ok(color)
}

fn read_bytes_per_sample(decoder: &mut Decoder<impl Read + Seek>) -> Result<usize> {
    let bits = unsigned_tag_values(decoder, Tag::BitsPerSample)?;
    let all_alike = bits
        .iter()
        .all(|sample_bits| Some(sample_bits) == bits.first());
    match bits.first() {
        Some(8) if all_alike => Ok(1),
        Some(16) if all_alike => Ok(2),
        _ => Err(Error::Unsupported("its samples are neither 8 nor 16 bit")),
    }
}

fn reject_other_than_unsigned_samples(decoder: &mut Decoder<impl Read + Seek>) -> Result<()> {
    let formats = unsigned_tag_values(decoder, Tag::SampleFormat)?;
    match formats
        .iter()
        .find(|&&format| format != UNSIGNED_INTEGER_SAMPLES)
    {
        None => Ok(()),
        Some(&FLOATING_POINT_SAMPLES) => Err(Error::Unsupported("it has floating-point samples")),
        Some(_) => Err(Error::Unsupported("it has signed samples")),
    }
}

fn read_compression(decoder: &mut Decoder<impl Read + Seek>) -> Result<Compression> {
    let compression = match first_unsigned(decoder, Tag::Compression, NOT_COMPRESSED)? {
        NOT_COMPRESSED => Compression::None,
        LZW => Compression::Lzw,
        PACKBITS => Compression::PackBits,
        deflate if DEFLATE_COMPRESSIONS.contains(&deflate) => Compression::Deflate,
        jpeg if JPEG_COMPRESSIONS.contains(&jpeg) => {
            return Err(Error::Unsupported("it is a JPEG-compressed TIFF"));
        }
        _ => return Err(Error::Unsupported("it uses an unknown compression")),
    };
    Ok(compression)
}

fn unsigned_tag_values(decoder: &mut Decoder<impl Read + Seek>, tag: Tag) -> Result<Vec<u16>> {
    let values = decoder
        .find_tag_unsigned_vec::<u16>(tag)
        .map_err(decode_failure)?;
    Ok(values.unwrap_or_default())
}

fn first_unsigned(decoder: &mut Decoder<impl Read + Seek>, tag: Tag, default: u16) -> Result<u16> {
    let values = unsigned_tag_values(decoder, tag)?;
    Ok(values.first().copied().unwrap_or(default))
}

/// Where the strips or tiles are, a band being those that share their rows.
struct Pieces {
    offsets: Vec<u64>,
    byte_counts: Vec<u64>,
    width: usize,
    height: usize,
    across: usize,
    bands: usize,
}

impl Pieces {
    fn rows_in_band(&self, band: usize, picture_height: usize) -> usize {
        self.height.min(picture_height - band * self.height)
    }
}

fn read_pieces(
    decoder: &mut Decoder<impl Read + Seek>,
    layout: &Layout,
    reduction: Reduction,
) -> Result<Pieces> {
    let (offsets_tag, byte_counts_tag) = match decoder.get_chunk_type() {
        ChunkType::Strip => (Tag::StripOffsets, Tag::StripByteCounts),
        ChunkType::Tile => (Tag::TileOffsets, Tag::TileByteCounts),
    };
    let offsets = decoder
        .get_tag_u64_vec(offsets_tag)
        .map_err(decode_failure)?;
    let byte_counts = decoder
        .get_tag_u64_vec(byte_counts_tag)
        .map_err(decode_failure)?;
    let (width, height) = decoder.chunk_dimensions();
    let (width, height) = (width as usize, reduction.source_height.min(height as usize));
    let stored_row_bytes =
        width as u64 * layout.piece_samples() as u64 * layout.bytes_per_sample as u64;
    if stored_row_bytes > MAX_STORED_ROW_BYTES {
        return Err(Error::Corrupt("its tiles are impossibly wide"));
    }
    Ok(Pieces {
        offsets,
        byte_counts,
        width,
        height,
        across: reduction.source_width.div_ceil(width),
        bands: reduction.source_height.div_ceil(height),
    })
}

fn reduce_piece_by_piece(
    reader: &mut (impl Read + Seek),
    layout: &Layout,
    pieces: &Pieces,
    reduction: Reduction,
) -> Result<Vec<u8>> {
    let pixel = PixelLayout {
        color: layout.color,
        alpha: layout.alpha,
        samples_per_pixel: layout.piece_samples(),
    };
    let row_length = reduction.source_width * layout.piece_samples();
    let mut flattened = Vec::new();
    let mut reducer = Reducer::new(reduction, layout.color.channels());
    for band in 0..pieces.bands {
        let mut piece = open_piece(reader, layout, pieces, 0, band)?;
        for _ in 0..pieces.rows_in_band(band, reduction.source_height) {
            // A tile is padded past the picture's edge.
            let row = &piece.next_row(layout)?[..row_length];
            flatten_on_white(row, pixel, &mut flattened);
            reducer.push_row(&flattened);
        }
    }
    reducer.finish()
}

// Tiles side by side, and separate planes, have to be gathered before a row is complete.
fn reduce_band_by_band(
    reader: &mut (impl Read + Seek),
    layout: &Layout,
    pieces: &Pieces,
    reduction: Reduction,
) -> Result<Vec<u8>> {
    let pixel = PixelLayout {
        color: layout.color,
        alpha: layout.alpha,
        samples_per_pixel: layout.kept_samples(),
    };
    let (width, height) = (reduction.source_width, reduction.source_height);
    let row_length = width * layout.kept_samples();
    if row_length as u64 * pieces.height as u64 > MAX_DECODED_BYTES as u64 {
        return Err(Error::PictureInOnePiece { width, height });
    }
    let mut flattened = Vec::new();
    let mut reducer = Reducer::new(reduction, layout.color.channels());
    for band_index in 0..pieces.bands {
        let rows = pieces.rows_in_band(band_index, height);
        // Zeroed pages cost nothing until written, so a file that claims a huge band and then
        // fails to deliver it is refused cheaply.
        let mut band = vec![0; row_length * rows];
        read_band(reader, layout, pieces, band_index, &mut band, row_length)?;
        for row in band.chunks_exact(row_length) {
            flatten_on_white(row, pixel, &mut flattened);
            reducer.push_row(&flattened);
        }
    }
    reducer.finish()
}

fn read_band(
    reader: &mut (impl Read + Seek),
    layout: &Layout,
    pieces: &Pieces,
    band_index: usize,
    band: &mut [u8],
    row_length: usize,
) -> Result<()> {
    let kept = layout.kept_samples();
    let planes = match layout.separate_planes {
        true => kept,
        false => 1,
    };
    for plane in 0..planes {
        for column in 0..pieces.across {
            let index = (plane * pieces.bands + band_index) * pieces.across + column;
            let mut piece = open_piece(reader, layout, pieces, plane, index)?;
            let left = column * pieces.width * kept;
            for band_row in band.chunks_exact_mut(row_length) {
                let stored = piece.next_row(layout)?;
                let pixels = band_row[left..].chunks_exact_mut(kept);
                for (pixel, decoded) in pixels.zip(stored.chunks_exact(layout.piece_samples())) {
                    match layout.separate_planes {
                        true => pixel[plane] = decoded[0],
                        false => pixel.copy_from_slice(&decoded[..kept]),
                    }
                }
            }
        }
    }
    Ok(())
}

fn open_piece<'a, R: Read + Seek>(
    reader: &'a mut R,
    layout: &Layout,
    pieces: &Pieces,
    plane: usize,
    index: usize,
) -> Result<PieceRows<&'a mut R>> {
    let (Some(&offset), Some(&byte_count)) =
        (pieces.offsets.get(index), pieces.byte_counts.get(index))
    else {
        return Err(Error::Corrupt("a strip or tile is missing"));
    };
    reader.seek(SeekFrom::Start(offset))?;
    let packed = reader.take(byte_count);
    let stream = match layout.compression {
        Compression::None => Unpacking::Stored(packed),
        Compression::Lzw => Unpacking::Lzw(LzwReader::new(packed)),
        Compression::Deflate => Unpacking::Deflated(ZlibDecoder::new(packed)),
        Compression::PackBits => Unpacking::PackBits(BufReader::new(packed)),
    };
    let row_samples = pieces.width * layout.piece_samples();
    Ok(PieceRows {
        stream,
        stored: vec![0; row_samples * layout.bytes_per_sample],
        wide: Vec::new(),
        eight_bits: Vec::with_capacity(row_samples),
        inverted: layout.white_is_zero && plane == 0,
    })
}

/// The rows of one strip or tile, as 8-bit samples.
struct PieceRows<R> {
    stream: Unpacking<R>,
    stored: Vec<u8>,
    wide: Vec<u16>,
    eight_bits: Vec<u8>,
    inverted: bool,
}

impl<R: Read> PieceRows<R> {
    fn next_row(&mut self, layout: &Layout) -> Result<&[u8]> {
        self.stream.read_row(&mut self.stored)?;
        let pixel = layout.piece_samples();
        self.eight_bits.clear();
        match layout.bytes_per_sample {
            1 => {
                self.eight_bits.extend_from_slice(&self.stored);
                if layout.predicted {
                    add_the_pixel_before(&mut self.eight_bits, pixel, u8::wrapping_add);
                }
            }
            _ => {
                let from_bytes = match layout.big_endian {
                    true => u16::from_be_bytes,
                    false => u16::from_le_bytes,
                };
                let (samples, _) = self.stored.as_chunks::<2>();
                self.wide.clear();
                self.wide
                    .extend(samples.iter().map(|&sample| from_bytes(sample)));
                if layout.predicted {
                    add_the_pixel_before(&mut self.wide, pixel, u16::wrapping_add);
                }
                self.eight_bits
                    .extend(self.wide.iter().map(|&sample| eight_bits_of(sample)));
            }
        }
        if self.inverted {
            for sample in self.eight_bits.iter_mut().step_by(pixel) {
                *sample = u8::MAX - *sample;
            }
        }
        Ok(&self.eight_bits)
    }
}

// The horizontal predictor stores each sample as its difference from that of the pixel before
// (TIFF 6.0 §14).
fn add_the_pixel_before<S: Copy>(row: &mut [S], samples_per_pixel: usize, add: fn(S, S) -> S) {
    for position in samples_per_pixel..row.len() {
        row[position] = add(row[position], row[position - samples_per_pixel]);
    }
}

enum Unpacking<R> {
    Stored(Take<R>),
    Lzw(LzwReader<Take<R>>),
    Deflated(ZlibDecoder<Take<R>>),
    PackBits(BufReader<Take<R>>),
}

impl<R: Read> Unpacking<R> {
    fn read_row(&mut self, row: &mut [u8]) -> Result<()> {
        match self {
            Unpacking::Stored(packed) => fill(packed, row),
            Unpacking::Lzw(unpacked) => fill(unpacked, row),
            Unpacking::Deflated(unpacked) => fill(unpacked, row),
            // Each row is packed on its own (TIFF 6.0 §9).
            Unpacking::PackBits(packed) => unpack_packbits_row(packed, row),
        }
    }
}

// The longest string of a 12-bit LZW table is under 4 KiB.
const HELD_LZW_BYTES: usize = 16 * 1024;

// weezl 0.1.12 loses or withholds output when asked for less than one string at a time, as the
// `tiff` crate asks it to, so it is always given room for more.
struct LzwReader<R> {
    packed: BufReader<R>,
    decoder: weezl::decode::Decoder,
    held: Vec<u8>,
    handed_out: usize,
    held_length: usize,
}

impl<R: Read> LzwReader<R> {
    fn new(packed: R) -> Self {
        Self {
            packed: BufReader::new(packed),
            decoder: weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8),
            held: vec![0; HELD_LZW_BYTES],
            handed_out: 0,
            held_length: 0,
        }
    }
}

impl<R: Read> Read for LzwReader<R> {
    fn read(&mut self, destination: &mut [u8]) -> io::Result<usize> {
        while self.handed_out == self.held_length {
            let packed = self.packed.fill_buf()?;
            let step = self.decoder.decode_bytes(packed, &mut self.held);
            self.packed.consume(step.consumed_in);
            self.handed_out = 0;
            self.held_length = step.consumed_out;
            step.status
                .map_err(|failure| io::Error::new(io::ErrorKind::InvalidData, failure))?;
            if step.consumed_in == 0 && step.consumed_out == 0 {
                return Ok(0);
            }
        }
        let length = destination.len().min(self.held_length - self.handed_out);
        destination[..length]
            .copy_from_slice(&self.held[self.handed_out..self.handed_out + length]);
        self.handed_out += length;
        Ok(length)
    }
}

fn decode_failure(failure: tiff::TiffError) -> Error {
    Error::Decode(failure.to_string())
}
