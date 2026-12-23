// The raw parser reads the directory; the strips and tiles are unpacked here, a row at a time, so
// that even a picture stored as one strip is never held whole.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Take};

use flate2::read::ZlibDecoder;
use photorig_core::Orientation;

use super::reduce::{Reducer, Reduction};
use super::{
    Alpha, Color, ENDS_EARLY, PictureHeader, PixelLayout, Reduced, eight_bits_of, fill,
    flatten_on_white, unpack_packbits_row,
};
use crate::decode::MAX_DECODED_BYTES;
use crate::tiff::{ByteOrder, Ifd, PagedSource, Tiff, none_if_damaged};
use crate::{Error, RawInfo, Result};

// TIFF 6.0 §8 tags; the profile's is from ICC.1 Annex B.
const IMAGE_WIDTH: u16 = 256;
const IMAGE_LENGTH: u16 = 257;
const BITS_PER_SAMPLE: u16 = 258;
const COMPRESSION: u16 = 259;
const PHOTOMETRIC_INTERPRETATION: u16 = 262;
const STRIP_OFFSETS: u16 = 273;
const ORIENTATION: u16 = 274;
const SAMPLES_PER_PIXEL: u16 = 277;
const ROWS_PER_STRIP: u16 = 278;
const STRIP_BYTE_COUNTS: u16 = 279;
const PLANAR_CONFIGURATION: u16 = 284;
const PREDICTOR: u16 = 317;
const TILE_WIDTH: u16 = 322;
const TILE_LENGTH: u16 = 323;
const TILE_OFFSETS: u16 = 324;
const TILE_BYTE_COUNTS: u16 = 325;
const EXTRA_SAMPLES: u16 = 338;
const SAMPLE_FORMAT: u16 = 339;
const ICC_PROFILE: u16 = 34675;
// TIFF 6.0 PhotometricInterpretation values; 9 and 10 are from TIFF Tech Note 1 and RFC 2301.
const WHITE_IS_ZERO: u32 = 0;
const BLACK_IS_ZERO: u32 = 1;
const RGB: u32 = 2;
const PALETTE: u32 = 3;
const CMYK: u32 = 5;
const YCBCR: u32 = 6;
const LAB_KINDS: [u32; 3] = [8, 9, 10];
// TIFF 6.0 ExtraSamples, SampleFormat, PlanarConfiguration and Predictor values.
const ASSOCIATED_ALPHA: u32 = 1;
const UNASSOCIATED_ALPHA: u32 = 2;
const UNSIGNED_INTEGER_SAMPLES: u32 = 1;
const FLOATING_POINT_SAMPLES: u32 = 3;
const SEPARATE_PLANES: u32 = 2;
const NO_PREDICTOR: u32 = 1;
const HORIZONTAL_PREDICTOR: u32 = 2;
// TIFF 6.0 Compression values; 7 is from TIFF Tech Note 2, 8 and 32946 from Adobe's notes.
const NOT_COMPRESSED: u32 = 1;
const LZW: u32 = 5;
const JPEG_COMPRESSIONS: [u32; 2] = [6, 7];
const DEFLATE_COMPRESSIONS: [u32; 2] = [8, 32946];
const PACKBITS: u32 = 32773;
// Room for the largest color profiles in use, of a few megabytes.
const MAX_PROFILE_BYTES: u64 = 16 << 20;
// A strip for every row of the tallest picture opened, in each of four planes, and some to spare.
const MAX_PIECES: usize = 1 << 21;
// As many channels as Photoshop writes.
const MAX_SAMPLES_PER_PIXEL: u32 = 56;
// A row of the widest picture opened, with every channel at 16 bit, takes about half this.
const MAX_STORED_ROW_BYTES: u64 = 64 << 20;

pub(super) fn read_header(mut reader: impl Read + Seek) -> Result<PictureHeader> {
    let exif = RawInfo::from_reader(&mut reader).unwrap_or_default();
    let mut directory = Directory::first_of(&mut reader)?;
    let size = (
        directory.value_or(IMAGE_WIDTH, 0)?,
        directory.value_or(IMAGE_LENGTH, 0)?,
    );
    Ok(PictureHeader {
        size,
        icc_profile: directory.icc_profile()?,
        exif,
    })
}

pub(super) fn decode(mut reader: impl Read + Seek, long_edge: Option<u32>) -> Result<Reduced> {
    let mut directory = Directory::first_of(&mut reader)?;
    let layout = read_layout(&mut directory)?;
    let width = directory.value_or(IMAGE_WIDTH, 0)? as usize;
    let height = directory.value_or(IMAGE_LENGTH, 0)? as usize;
    let reduction = Reduction::to_fit(width, height, long_edge)?;
    let pieces = read_pieces(&mut directory, &layout, reduction)?;
    let icc_profile = directory.icc_profile()?;
    let orientation = none_if_damaged(directory.value(ORIENTATION))?
        .flatten()
        .and_then(|value| u16::try_from(value).ok())
        .map_or_else(Default::default, Orientation::from_exif);
    let whole_rows_in_each_piece = pieces.across == 1 && !layout.separate_planes;
    let samples = match whole_rows_in_each_piece {
        true => reduce_piece_by_piece(&mut reader, &layout, &pieces, reduction),
        false => reduce_band_by_band(&mut reader, &layout, &pieces, reduction),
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

// The first directory, which is the first page.
struct Directory<'a, R> {
    source: PagedSource<'a, R>,
    tiff: Tiff,
    ifd: Ifd,
}

impl<'a, R: Read + Seek> Directory<'a, R> {
    fn first_of(reader: &'a mut R) -> Result<Self> {
        let mut source = PagedSource::new(reader)?;
        let header = Tiff::open(&mut source, 0).map_err(|failure| match failure {
            Error::NotTiff => ENDS_EARLY,
            other => other,
        })?;
        let ifd = header.tiff.read_ifd(&mut source, header.first_ifd_offset)?;
        Ok(Self {
            source,
            tiff: header.tiff,
            ifd,
        })
    }

    fn icc_profile(&mut self) -> Result<Option<Vec<u8>>> {
        self.tiff
            .read_bytes(&mut self.source, &self.ifd, ICC_PROFILE, MAX_PROFILE_BYTES)
    }

    // Empty where the tag is absent.
    fn values(&mut self, tag: u16, longest_accepted: usize) -> Result<Vec<u32>> {
        match self.ifd.entry(tag) {
            Some(entry) => self.tiff.read_unsigned_values_up_to(
                &mut self.source,
                entry,
                longest_accepted as u32,
            ),
            None => Ok(Vec::new()),
        }
    }

    fn value(&mut self, tag: u16) -> Result<Option<u32>> {
        Ok(self.values(tag, 1)?.first().copied())
    }

    fn value_or(&mut self, tag: u16, default: u32) -> Result<u32> {
        Ok(self.value(tag)?.unwrap_or(default))
    }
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

fn read_layout(directory: &mut Directory<impl Read + Seek>) -> Result<Layout> {
    let photometric = directory.value_or(PHOTOMETRIC_INTERPRETATION, u32::MAX)?;
    let color = color_of(photometric)?;
    let bytes_per_sample = read_bytes_per_sample(directory)?;
    reject_other_than_unsigned_samples(directory)?;
    let compression = read_compression(directory)?;
    let predicted = match directory.value_or(PREDICTOR, NO_PREDICTOR)? {
        NO_PREDICTOR => false,
        HORIZONTAL_PREDICTOR => true,
        _ => return Err(Error::Unsupported("it uses an unknown predictor")),
    };
    let alpha = match directory.value(EXTRA_SAMPLES)? {
        Some(ASSOCIATED_ALPHA) => Alpha::Premultiplied,
        Some(UNASSOCIATED_ALPHA) => Alpha::Straight,
        _ => Alpha::Absent,
    };
    let stored_samples = directory.value_or(SAMPLES_PER_PIXEL, 1)?;
    if stored_samples > MAX_SAMPLES_PER_PIXEL {
        return Err(Error::Unsupported("it has too many channels"));
    }
    let separate_planes = directory.value(PLANAR_CONFIGURATION)? == Some(SEPARATE_PLANES);
    let layout = Layout {
        color,
        alpha,
        stored_samples: stored_samples as usize,
        separate_planes,
        bytes_per_sample,
        compression,
        predicted,
        big_endian: directory.tiff.byte_order == ByteOrder::Big,
        white_is_zero: photometric == WHITE_IS_ZERO,
    };
    if layout.stored_samples < layout.kept_samples() {
        return Err(Error::Corrupt("too few samples for its colours"));
    }
    Ok(layout)
}

fn color_of(photometric: u32) -> Result<Color> {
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

fn read_bytes_per_sample(directory: &mut Directory<impl Read + Seek>) -> Result<usize> {
    let bits = directory.values(BITS_PER_SAMPLE, MAX_SAMPLES_PER_PIXEL as usize)?;
    let all_alike = bits
        .iter()
        .all(|sample_bits| Some(sample_bits) == bits.first());
    match bits.first() {
        Some(8) if all_alike => Ok(1),
        Some(16) if all_alike => Ok(2),
        _ => Err(Error::Unsupported("its samples are neither 8 nor 16 bit")),
    }
}

fn reject_other_than_unsigned_samples(directory: &mut Directory<impl Read + Seek>) -> Result<()> {
    let formats = directory.values(SAMPLE_FORMAT, MAX_SAMPLES_PER_PIXEL as usize)?;
    match formats
        .iter()
        .find(|&&format| format != UNSIGNED_INTEGER_SAMPLES)
    {
        None => Ok(()),
        Some(&FLOATING_POINT_SAMPLES) => Err(Error::Unsupported("it has floating-point samples")),
        Some(_) => Err(Error::Unsupported("it has signed samples")),
    }
}

fn read_compression(directory: &mut Directory<impl Read + Seek>) -> Result<Compression> {
    let compression = match directory.value_or(COMPRESSION, NOT_COMPRESSED)? {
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

// A band is the strips or tiles that share their rows.
struct Pieces {
    offsets: Vec<u32>,
    byte_counts: Vec<u32>,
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
    directory: &mut Directory<impl Read + Seek>,
    layout: &Layout,
    reduction: Reduction,
) -> Result<Pieces> {
    let (source_width, source_height) = (reduction.source_width, reduction.source_height);
    // Without RowsPerStrip the whole picture is one strip (TIFF 6.0 §8).
    let (offsets_tag, byte_counts_tag, width, height) = match directory.ifd.entry(TILE_OFFSETS) {
        Some(_) => (
            TILE_OFFSETS,
            TILE_BYTE_COUNTS,
            directory.value_or(TILE_WIDTH, 0)? as usize,
            directory.value_or(TILE_LENGTH, 0)? as usize,
        ),
        None => (
            STRIP_OFFSETS,
            STRIP_BYTE_COUNTS,
            source_width,
            directory.value_or(ROWS_PER_STRIP, u32::MAX)? as usize,
        ),
    };
    if width == 0 || height == 0 {
        return Err(Error::Corrupt("its strips or tiles have no size"));
    }
    let height = height.min(source_height);
    let stored_row_bytes =
        width as u64 * layout.piece_samples() as u64 * layout.bytes_per_sample as u64;
    if stored_row_bytes > MAX_STORED_ROW_BYTES {
        return Err(Error::Corrupt("its tiles are impossibly wide"));
    }
    let across = source_width.div_ceil(width);
    let bands = source_height.div_ceil(height);
    let planes = match layout.separate_planes {
        true => layout.stored_samples,
        false => 1,
    };
    let count = across * bands * planes;
    if count > MAX_PIECES {
        return Err(Error::Corrupt("it has impossibly many strips or tiles"));
    }
    let offsets = directory.values(offsets_tag, count + 1)?;
    let byte_counts = directory.values(byte_counts_tag, count + 1)?;
    if offsets.len() != count || byte_counts.len() != count {
        return Err(Error::Corrupt("its strips or tiles do not add up"));
    }
    Ok(Pieces {
        offsets,
        byte_counts,
        width,
        height,
        across,
        bands,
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
    reader.seek(SeekFrom::Start(u64::from(pieces.offsets[index])))?;
    let packed = reader.take(u64::from(pieces.byte_counts[index]));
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
