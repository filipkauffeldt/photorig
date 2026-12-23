// Reads the merged picture of a PSD or PSB file, as laid out in the Adobe Photoshop File Formats
// Specification (https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/).

use std::io::{Read, Seek, SeekFrom};

use super::reduce::{Reducer, Reduction};
use super::{
    Color, ENDS_EARLY, PictureHeader, Reduced, eight_bits_of, facts_in_exif, fill,
    unpack_packbits_row,
};
use crate::{Error, Result};

// "File Header": version 1 is PSD, 2 is PSB, whose longer lengths are 8 and 4 bytes.
const PSD_VERSION: u16 = 1;
const PSB_VERSION: u16 = 2;
const MAX_CHANNELS: u16 = 56;
const GRAYSCALE_MODE: u16 = 1;
const RGB_MODE: u16 = 3;
// "Image Resource IDs".
const ICC_PROFILE_RESOURCE: u16 = 1039;
const VERSION_INFO_RESOURCE: u16 = 1057;
const EXIF_RESOURCE: u16 = 1058;
// "Image Data": compression methods.
const RAW_DATA: u16 = 0;
const RLE_DATA: u16 = 1;
// Room for the largest color profiles in use, of a few megabytes.
const MAX_RESOURCE_BYTES: u64 = 16 << 20;

pub(super) fn read_header(mut reader: impl Read + Seek) -> Result<PictureHeader> {
    let header = read_file_header(&mut reader)?;
    let resources = read_image_resources(&mut reader)?;
    Ok(PictureHeader {
        size: (header.width as u32, header.height as u32),
        icc_profile: resources.icc_profile,
        exif: facts_in_exif(resources.exif.as_deref()),
    })
}

pub(super) fn decode(mut reader: impl Read + Seek, long_edge: Option<u32>) -> Result<Reduced> {
    let header = read_file_header(&mut reader)?;
    let format = sample_format(&header)?;
    let resources = read_image_resources(&mut reader)?;
    if !resources.has_merged_picture {
        return Err(Error::NoMergedPicture);
    }
    let layer_section_length = read_length(&mut reader, header.large)?;
    skip(&mut reader, layer_section_length)?;
    let reduction = Reduction::to_fit(header.width, header.height, long_edge)?;
    let samples = reduce_merged_picture(&mut reader, &header, format, reduction)?;
    Ok(Reduced {
        width: reduction.reduced_width(),
        height: reduction.reduced_height(),
        color: format.color,
        samples,
        icc_profile: resources.icc_profile,
        orientation: facts_in_exif(resources.exif.as_deref()).orientation,
    })
}

struct Header {
    large: bool,
    channels: usize,
    width: usize,
    height: usize,
    depth: u16,
    color_mode: u16,
}

#[derive(Clone, Copy)]
struct SampleFormat {
    color: Color,
    bytes_per_sample: usize,
}

// "File Header", then the length of the "Color Mode Data", which only unopened modes use.
fn read_file_header(reader: &mut (impl Read + Seek)) -> Result<Header> {
    let _signature: [u8; 4] = read_array(reader)?;
    let large = match read_u16(reader)? {
        PSD_VERSION => false,
        PSB_VERSION => true,
        _ => return Err(Error::Corrupt("unknown Photoshop file version")),
    };
    let _reserved: [u8; 6] = read_array(reader)?;
    let channels = read_u16(reader)?;
    if channels > MAX_CHANNELS {
        return Err(Error::Corrupt("impossible channel count"));
    }
    let height = read_u32(reader)? as usize;
    let width = read_u32(reader)? as usize;
    let depth = read_u16(reader)?;
    let color_mode = read_u16(reader)?;
    let color_mode_length = read_u32(reader)?;
    skip(reader, u64::from(color_mode_length))?;
    Ok(Header {
        large,
        channels: usize::from(channels),
        width,
        height,
        depth,
        color_mode,
    })
}

fn sample_format(header: &Header) -> Result<SampleFormat> {
    let color = match header.color_mode {
        GRAYSCALE_MODE => Color::Gray,
        RGB_MODE => Color::Rgb,
        0 => return Err(Error::Unsupported("it is a bitmap picture")),
        2 => return Err(Error::Unsupported("it has indexed colour")),
        4 => return Err(Error::Unsupported("it is CMYK")),
        7 => return Err(Error::Unsupported("it is a multichannel picture")),
        8 => return Err(Error::Unsupported("it is a duotone picture")),
        9 => return Err(Error::Unsupported("it is Lab")),
        _ => return Err(Error::Unsupported("it has an unknown kind of colour")),
    };
    let bytes_per_sample = match header.depth {
        8 => 1,
        16 => 2,
        _ => return Err(Error::Unsupported("its samples are neither 8 nor 16 bit")),
    };
    if header.channels < color.channels() {
        return Err(Error::Corrupt("impossible channel count"));
    }
    Ok(SampleFormat {
        color,
        bytes_per_sample,
    })
}

struct Resources {
    has_merged_picture: bool,
    icc_profile: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
}

// A damaged resource ends the walk; the section's length still leads past it.
fn read_image_resources(reader: &mut (impl Read + Seek)) -> Result<Resources> {
    let section_length = u64::from(read_u32(reader)?);
    let section_end = reader.stream_position()? + section_length;
    let mut resources = Resources {
        has_merged_picture: true,
        icc_profile: None,
        exif: None,
    };
    while reader.stream_position()? < section_end {
        match read_resource(reader, section_end) {
            Ok((VERSION_INFO_RESOURCE, Some(data))) => {
                // The flag follows the 4-byte version ("Version Info").
                resources.has_merged_picture = data.get(4) != Some(&0);
            }
            Ok((ICC_PROFILE_RESOURCE, data)) => resources.icc_profile = data,
            Ok((EXIF_RESOURCE, data)) => resources.exif = data,
            Ok(_) => {}
            Err(Error::Io(failure)) => return Err(Error::Io(failure)),
            Err(_) => break,
        }
    }
    reader.seek(SeekFrom::Start(section_end))?;
    Ok(resources)
}

// The data comes back for the resources read above and is skipped for the rest.
fn read_resource(
    reader: &mut (impl Read + Seek),
    section_end: u64,
) -> Result<(u16, Option<Vec<u8>>)> {
    let _signature: [u8; 4] = read_array(reader)?;
    let id = read_u16(reader)?;
    // A Pascal string, padded so that it and its length byte are even.
    let [name_length] = read_array(reader)?;
    skip(reader, u64::from(name_length | 1))?;
    let data_length = u64::from(read_u32(reader)?);
    let padded_length = data_length + data_length % 2;
    if reader.stream_position()? + data_length > section_end {
        return Err(Error::Corrupt("a resource overruns its section"));
    }
    let wanted = [ICC_PROFILE_RESOURCE, VERSION_INFO_RESOURCE, EXIF_RESOURCE].contains(&id);
    if !wanted || data_length > MAX_RESOURCE_BYTES {
        skip(reader, padded_length)?;
        return Ok((id, None));
    }
    let mut data = vec![0; data_length as usize];
    fill(reader, &mut data)?;
    skip(reader, padded_length - data_length)?;
    Ok((id, Some(data)))
}

// The merged picture is stored plane after plane, so each channel is reduced on its own.
fn reduce_merged_picture(
    reader: &mut (impl Read + Seek),
    header: &Header,
    format: SampleFormat,
    reduction: Reduction,
) -> Result<Vec<u8>> {
    let compression = read_u16(reader)?;
    let mut rows = match compression {
        RAW_DATA => Rows::Raw,
        RLE_DATA => Rows::Packed {
            lengths: read_packed_row_lengths(reader, header, format)?.into_iter(),
            packed: Vec::new(),
        },
        _ => return Err(Error::Unsupported("its merged picture is ZIP-compressed")),
    };
    let mut row = vec![0; header.width * format.bytes_per_sample];
    let mut eight_bit_row = Vec::new();
    let mut planes = Vec::new();
    for _channel in 0..format.color.channels() {
        let mut reducer = Reducer::new(reduction, 1);
        for _ in 0..header.height {
            rows.read_next(reader, &mut row)?;
            match format.bytes_per_sample {
                1 => reducer.push_row(&row),
                _ => {
                    let (samples, _) = row.as_chunks::<2>();
                    eight_bit_row.clear();
                    eight_bit_row.extend(
                        samples
                            .iter()
                            .map(|&sample| eight_bits_of(u16::from_be_bytes(sample))),
                    );
                    reducer.push_row(&eight_bit_row);
                }
            }
        }
        planes.push(reducer.finish()?);
    }
    Ok(interleave(planes))
}

fn read_packed_row_lengths(
    reader: &mut (impl Read + Seek),
    header: &Header,
    format: SampleFormat,
) -> Result<Vec<u32>> {
    let length_bytes: u64 = if header.large { 4 } else { 2 };
    let wanted = header.height * format.color.channels();
    let lengths = (0..wanted)
        .map(|_| match header.large {
            true => read_u32(reader),
            false => read_u16(reader).map(u32::from),
        })
        .collect::<Result<Vec<u32>>>()?;
    let other_rows = (header.height * header.channels - wanted) as u64;
    skip(reader, other_rows * length_bytes)?;
    Ok(lengths)
}

enum Rows {
    Raw,
    Packed {
        lengths: std::vec::IntoIter<u32>,
        packed: Vec<u8>,
    },
}

impl Rows {
    fn read_next(&mut self, reader: &mut impl Read, row: &mut [u8]) -> Result<()> {
        match self {
            Rows::Raw => fill(reader, row),
            Rows::Packed { lengths, packed } => {
                let length = lengths.next().map_or(0, |length| length as usize);
                // Even a literal count before every byte only doubles a row.
                if length > 2 * row.len() + 1 {
                    return Err(Error::Corrupt("a packed row is longer than it can be"));
                }
                packed.resize(length, 0);
                fill(reader, packed)?;
                unpack_packbits_row(&mut packed.as_slice(), row)
            }
        }
    }
}

fn interleave(mut planes: Vec<Vec<u8>>) -> Vec<u8> {
    if planes.len() == 1 {
        return planes.swap_remove(0);
    }
    let channels = planes.len();
    let mut interleaved = vec![0; planes.first().map_or(0, Vec::len) * channels];
    for (channel, plane) in planes.into_iter().enumerate() {
        for (pixel, sample) in interleaved.chunks_exact_mut(channels).zip(plane) {
            pixel[channel] = sample;
        }
    }
    interleaved
}

fn read_length(reader: &mut impl Read, large: bool) -> Result<u64> {
    match large {
        true => read_array(reader).map(u64::from_be_bytes),
        false => read_u32(reader).map(u64::from),
    }
}

fn read_u16(reader: &mut impl Read) -> Result<u16> {
    read_array(reader).map(u16::from_be_bytes)
}

fn read_u32(reader: &mut impl Read) -> Result<u32> {
    read_array(reader).map(u32::from_be_bytes)
}

fn read_array<const LENGTH: usize>(reader: &mut impl Read) -> Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    fill(reader, &mut bytes)?;
    Ok(bytes)
}

fn skip(reader: &mut impl Seek, length: u64) -> Result<()> {
    let distance = i64::try_from(length).map_err(|_| ENDS_EARLY)?;
    reader.seek_relative(distance)?;
    Ok(())
}
