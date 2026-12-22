use std::io::Write;

use super::pattern;

/// The value of the sample at `(x, y, channel)`, as an 8-bit one.
type Value = Box<dyn Fn(u32, u32, u32) -> u8>;

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

#[derive(Clone, Copy)]
pub(super) enum Pieces {
    Strips { rows: u32 },
    Tiles { width: u32, height: u32 },
}

#[derive(Clone, Copy)]
pub(super) enum Compression {
    None,
    Lzw,
    Deflate,
    PackBits,
    /// Says JPEG and stores the samples as they are.
    Jpeg,
}

pub(super) struct TiffFile {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) claimed_size: Option<(u32, u32)>,
    pub(super) photometric: u16,
    pub(super) bits: u16,
    pub(super) samples: u16,
    pub(super) extra_samples: Option<u16>,
    pub(super) sample_format: Option<u16>,
    pub(super) pieces: Pieces,
    pub(super) separate_planes: bool,
    pub(super) big_endian: bool,
    pub(super) compression: Compression,
    pub(super) predictor: bool,
    pub(super) icc_profile: Option<Vec<u8>>,
    pub(super) orientation: Option<u16>,
    /// Entries written with another single value, or left out, to damage the file.
    pub(super) overridden: Vec<(u16, Option<u32>)>,
    pub(super) value: Value,
}

impl Clone for TiffFile {
    // `value` cannot be cloned; a clone shows the pattern.
    fn clone(&self) -> Self {
        Self {
            icc_profile: self.icc_profile.clone(),
            overridden: self.overridden.clone(),
            value: Box::new(pattern),
            ..*self
        }
    }
}

impl TiffFile {
    pub(super) fn rgb(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            claimed_size: None,
            photometric: 2,
            bits: 8,
            samples: 3,
            extra_samples: None,
            sample_format: None,
            pieces: Pieces::Strips { rows: 3 },
            separate_planes: false,
            big_endian: false,
            compression: Compression::None,
            predictor: false,
            icc_profile: None,
            orientation: None,
            overridden: Vec::new(),
            value: Box::new(pattern),
        }
    }

    pub(super) fn gray(width: u32, height: u32) -> Self {
        Self {
            photometric: 1,
            samples: 1,
            ..Self::rgb(width, height)
        }
    }

    pub(super) fn bytes(self) -> Vec<u8> {
        let mut file = if self.big_endian {
            b"MM\0\x2a\0\0\0\0".to_vec()
        } else {
            b"II\x2a\0\0\0\0\0".to_vec()
        };
        let (piece_offsets, piece_lengths): (Vec<u32>, Vec<u32>) = self
            .encoded_pieces()
            .into_iter()
            .map(|piece| {
                let offset = file.len() as u32;
                file.extend_from_slice(&piece);
                (offset, piece.len() as u32)
            })
            .unzip();
        let (width, height) = self.claimed_size.unwrap_or((self.width, self.height));
        let mut entries: Vec<(u16, u16, Vec<u32>)> = vec![
            (256, LONG, vec![width]),
            (257, LONG, vec![height]),
            (258, SHORT, vec![self.bits.into(); self.samples.into()]),
            (
                259,
                SHORT,
                vec![match self.compression {
                    Compression::None => 1,
                    Compression::Lzw => 5,
                    Compression::Deflate => 8,
                    Compression::Jpeg => 7,
                    Compression::PackBits => 32773,
                }],
            ),
            (262, SHORT, vec![self.photometric.into()]),
            (277, SHORT, vec![self.samples.into()]),
            (284, SHORT, vec![if self.separate_planes { 2 } else { 1 }]),
            (317, SHORT, vec![if self.predictor { 2 } else { 1 }]),
        ];
        match self.pieces {
            Pieces::Strips { rows } => entries.extend([
                (273, LONG, piece_offsets),
                (278, LONG, vec![rows]),
                (279, LONG, piece_lengths),
            ]),
            Pieces::Tiles { width, height } => entries.extend([
                (322, LONG, vec![width]),
                (323, LONG, vec![height]),
                (324, LONG, piece_offsets),
                (325, LONG, piece_lengths),
            ]),
        }
        entries.extend(
            self.orientation
                .map(|value| (274, SHORT, vec![value.into()])),
        );
        entries.extend(
            self.extra_samples
                .map(|value| (338, SHORT, vec![value.into()])),
        );
        entries.extend(
            self.sample_format
                .map(|value| (339, SHORT, vec![value.into(); self.samples.into()])),
        );
        entries.extend(self.icc_profile.as_ref().map(|profile| {
            (
                34675,
                UNDEFINED,
                profile.iter().map(|&byte| byte.into()).collect(),
            )
        }));
        for &(overridden_tag, value) in &self.overridden {
            entries.retain(|entry| entry.0 != overridden_tag);
            entries.extend(value.map(|value| (overridden_tag, LONG, vec![value])));
        }
        entries.sort_by_key(|entry| entry.0);
        self.append_directory(file, &entries)
    }

    fn encoded_pieces(&self) -> Vec<Vec<u8>> {
        let (piece_width, piece_height, padded) = match self.pieces {
            Pieces::Strips { rows } => (self.width, rows.min(self.height), false),
            Pieces::Tiles { width, height } => (width, height, true),
        };
        let planes = if self.separate_planes {
            self.samples
        } else {
            1
        };
        let mut pieces = Vec::new();
        for plane in 0..planes {
            for top in (0..self.height).step_by(piece_height as usize) {
                for left in (0..self.width).step_by(piece_width as usize) {
                    let rows = if padded {
                        piece_height
                    } else {
                        piece_height.min(self.height - top)
                    };
                    let channels: Vec<u16> = if self.separate_planes {
                        vec![plane]
                    } else {
                        (0..self.samples).collect()
                    };
                    let encoded_rows: Vec<Vec<u8>> = (top..top + rows)
                        .map(|y| self.encoded_row(left, y, piece_width, &channels))
                        .collect();
                    pieces.push(self.compressed(&encoded_rows));
                }
            }
        }
        pieces
    }

    fn encoded_row(&self, left: u32, y: u32, width: u32, channels: &[u16]) -> Vec<u8> {
        let mut samples: Vec<u16> = (left..left + width)
            .flat_map(|x| channels.iter().map(move |&channel| (x, channel)))
            .map(|(x, channel)| {
                let value = (self.value)(x, y, channel.into());
                let value = if self.photometric == 0 {
                    255 - value
                } else {
                    value
                };
                if self.bits == 16 {
                    u16::from(value) * 257
                } else {
                    u16::from(value)
                }
            })
            .collect();
        if self.predictor {
            for position in (channels.len()..samples.len()).rev() {
                samples[position] =
                    samples[position].wrapping_sub(samples[position - channels.len()]);
            }
        }
        samples
            .into_iter()
            .flat_map(|sample| match (self.bits, self.big_endian) {
                (16, true) => sample.to_be_bytes().to_vec(),
                (16, false) => sample.to_le_bytes().to_vec(),
                _ => vec![sample as u8],
            })
            .collect()
    }

    fn compressed(&self, rows: &[Vec<u8>]) -> Vec<u8> {
        let bytes = &rows.concat();
        match self.compression {
            Compression::None | Compression::Jpeg => bytes.to_vec(),
            Compression::Deflate => zlib(bytes),
            Compression::PackBits => rows.iter().flat_map(|row| pack_bits(row)).collect(),
            Compression::Lzw => {
                weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
                    .encode(bytes)
                    .unwrap()
            }
        }
    }

    fn append_directory(&self, mut file: Vec<u8>, entries: &[(u16, u16, Vec<u32>)]) -> Vec<u8> {
        let short = |value: u16| match self.big_endian {
            true => value.to_be_bytes(),
            false => value.to_le_bytes(),
        };
        let long = |value: u32| match self.big_endian {
            true => value.to_be_bytes(),
            false => value.to_le_bytes(),
        };
        let mut directory = short(entries.len() as u16).to_vec();
        for (tag, value_type, values) in entries {
            let encoded: Vec<u8> = values
                .iter()
                .flat_map(|&value| match *value_type {
                    SHORT => short(value as u16).to_vec(),
                    LONG => long(value).to_vec(),
                    _ => vec![value as u8],
                })
                .collect();
            directory.extend(short(*tag));
            directory.extend(short(*value_type));
            directory.extend(long(values.len() as u32));
            if encoded.len() <= 4 {
                directory.extend(&encoded);
                directory.extend(vec![0; 4 - encoded.len()]);
            } else {
                directory.extend(long(file.len() as u32));
                file.extend(encoded);
            }
        }
        directory.extend(long(0));
        let directory_offset = long(file.len() as u32);
        file[4..8].copy_from_slice(&directory_offset);
        file.extend(directory);
        file
    }
}

const SHORT: u16 = 3;
const LONG: u16 = 4;
const UNDEFINED: u16 = 7;

pub(super) struct PngFile {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) claimed_size: Option<(u32, u32)>,
    pub(super) bits: u8,
    /// As in IHDR: 0 grey, 2 RGB, 3 palette, 6 RGBA.
    pub(super) color_type: u8,
    pub(super) interlaced: bool,
    pub(super) chunks_before_pixels: Vec<([u8; 4], Vec<u8>)>,
    pub(super) chunks_after_pixels: Vec<([u8; 4], Vec<u8>)>,
    pub(super) value: Value,
}

pub(super) fn iccp(profile: &[u8]) -> Vec<u8> {
    let mut data = b"profile\0\0".to_vec();
    data.extend(zlib(profile));
    data
}

// Adam7 passes as (first column, first row, column step, row step).
const ADAM7_PASSES: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

impl PngFile {
    pub(super) fn rgb(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            claimed_size: None,
            bits: 8,
            color_type: 2,
            interlaced: false,
            chunks_before_pixels: Vec::new(),
            chunks_after_pixels: Vec::new(),
            value: Box::new(pattern),
        }
    }

    pub(super) fn gray(width: u32, height: u32) -> Self {
        Self {
            color_type: 0,
            ..Self::rgb(width, height)
        }
    }

    // Each pixel its own palette entry, up to the 256 a palette holds.
    pub(super) fn palette(width: u32, height: u32) -> Self {
        let palette = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| [pattern(x, y, 0), pattern(x, y, 1), pattern(x, y, 2)])
            .collect();
        Self {
            color_type: 3,
            chunks_before_pixels: vec![(*b"PLTE", palette)],
            value: Box::new(move |x, y, _| (y * width + x) as u8),
            ..Self::rgb(width, height)
        }
    }

    pub(super) fn bytes(self) -> Vec<u8> {
        let (width, height) = self.claimed_size.unwrap_or((self.width, self.height));
        let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
        header.extend([self.bits, self.color_type, 0, 0, u8::from(self.interlaced)]);
        let passes = if self.interlaced {
            ADAM7_PASSES.to_vec()
        } else {
            vec![(0, 0, 1, 1)]
        };
        let scanlines: Vec<u8> = passes
            .into_iter()
            .flat_map(|pass| self.scanlines_of_pass(pass))
            .collect();

        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        let pixels = [(*b"IDAT", zlib(&scanlines))];
        let chunks = [(*b"IHDR", header)]
            .into_iter()
            .chain(self.chunks_before_pixels)
            .chain(pixels)
            .chain(self.chunks_after_pixels)
            .chain([(*b"IEND", Vec::new())]);
        for (chunk_type, data) in chunks {
            file.extend((data.len() as u32).to_be_bytes());
            let typed: Vec<u8> = chunk_type.into_iter().chain(data).collect();
            file.extend(&typed);
            file.extend(crc32fast::hash(&typed).to_be_bytes());
        }
        file
    }

    fn scanlines_of_pass(&self, (left, top, across, down): (u32, u32, u32, u32)) -> Vec<u8> {
        let channels = match self.color_type {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        };
        if left >= self.width {
            return Vec::new();
        }
        (top..self.height)
            .step_by(down as usize)
            .flat_map(|y| {
                let samples = (left..self.width)
                    .step_by(across as usize)
                    .flat_map(move |x| (0..channels).map(move |channel| (x, channel)))
                    .flat_map(move |(x, channel)| {
                        let value = (self.value)(x, y, channel);
                        vec![value; usize::from(self.bits / 8)]
                    });
                // Filter type 0: the bytes as they are.
                std::iter::once(0).chain(samples)
            })
            .collect()
    }
}

pub(super) struct PsdFile {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) large: bool,
    pub(super) bits: u16,
    pub(super) mode: u16,
    pub(super) channels: u16,
    pub(super) packed: bool,
    /// Overrides the compression method written.
    pub(super) compression: Option<u16>,
    pub(super) resources: Vec<(u16, Vec<u8>)>,
    pub(super) value: Value,
}

impl PsdFile {
    pub(super) fn rgb(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            large: false,
            bits: 8,
            mode: 3,
            channels: 3,
            packed: false,
            compression: None,
            resources: Vec::new(),
            value: Box::new(pattern),
        }
    }

    pub(super) fn gray(width: u32, height: u32) -> Self {
        Self {
            mode: 1,
            channels: 1,
            ..Self::rgb(width, height)
        }
    }

    pub(super) fn bytes(self) -> Vec<u8> {
        let mut file = b"8BPS".to_vec();
        file.extend(u16::to_be_bytes(if self.large { 2 } else { 1 }));
        file.extend([0; 6]);
        file.extend(self.channels.to_be_bytes());
        file.extend(self.height.to_be_bytes());
        file.extend(self.width.to_be_bytes());
        file.extend(self.bits.to_be_bytes());
        file.extend(self.mode.to_be_bytes());
        file.extend(0u32.to_be_bytes());
        let resources: Vec<u8> = self
            .resources
            .iter()
            .flat_map(|(id, data)| {
                let mut block = b"8BIM".to_vec();
                block.extend(id.to_be_bytes());
                block.extend([0, 0]);
                block.extend((data.len() as u32).to_be_bytes());
                block.extend(data);
                block.extend(vec![0; data.len() % 2]);
                block
            })
            .collect();
        file.extend((resources.len() as u32).to_be_bytes());
        file.extend(resources);
        // A layer section of made-up bytes, to be skipped.
        if self.large {
            file.extend(8u64.to_be_bytes());
        } else {
            file.extend(8u32.to_be_bytes());
        }
        file.extend([0xAB; 8]);
        file.extend(
            self.compression
                .unwrap_or(u16::from(self.packed))
                .to_be_bytes(),
        );
        self.append_planes(&mut file);
        file
    }

    fn append_planes(&self, file: &mut Vec<u8>) {
        let rows: Vec<Vec<u8>> = (0..u32::from(self.channels))
            .flat_map(|channel| (0..self.height).map(move |y| (channel, y)))
            .map(|(channel, y)| {
                (0..self.width)
                    .flat_map(|x| {
                        vec![(self.value)(x, y, channel); usize::from((self.bits / 8).max(1))]
                    })
                    .collect()
            })
            .collect();
        if !self.packed {
            file.extend(rows.concat());
            return;
        }
        let packed_rows: Vec<Vec<u8>> = rows.iter().map(|row| pack_bits(row)).collect();
        for packed in &packed_rows {
            if self.large {
                file.extend((packed.len() as u32).to_be_bytes());
            } else {
                file.extend((packed.len() as u16).to_be_bytes());
            }
        }
        file.extend(packed_rows.concat());
    }
}

// Pairs of equal bytes become repeats, the rest literals.
fn pack_bits(row: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    for group in row.chunk_by(|first, second| first == second) {
        for run in group.chunks(128) {
            match run.len() {
                1 => packed.extend([0, run[0]]),
                length => packed.extend([(257 - length) as u8, run[0]]),
            }
        }
    }
    packed
}
