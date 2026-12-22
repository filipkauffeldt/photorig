//! REDCODE has no public specification. FFmpeg's `libavformat/r3d.c` and ExifTool's
//! `Red.pm` describe it: blocks of a 32-bit size and a type, the last one an index of the clip.

use std::io::{self, Read, Seek, SeekFrom};

use super::{Completeness, read_array};

const BLOCK_HEADER_BYTES: u64 = 8;
const END_BLOCKS: [&[u8; 4]; 3] = [b"REOB", b"REOF", b"REOS"];
// FFmpeg r3d.c reads a version 1 end block this far before the end.
const VERSION_1_END_BLOCK_BYTES: u64 = 56;
// ExifTool Red.pm: version 2 blocks start on multiples of this.
const VERSION_2_BLOCK_ALIGNMENT: u64 = 4096;
// The one version 2 end block seen is 1.2 KB; this leaves room for much more metadata.
const VERSION_2_PLACES_LOOKED_AT: u64 = 16;

pub(super) fn completeness(file: &mut (impl Read + Seek), length: u64) -> io::Result<Completeness> {
    if length < BLOCK_HEADER_BYTES {
        return Ok(Completeness::Unproven);
    }
    Ok(match &read_block_header(file, 0)?.1 {
        b"RED1" => Completeness::whole_if(ends_with_version_1_end_block(file, length)?),
        // Too few clips have been seen to refuse one for having no end block.
        b"RED2" if ends_with_version_2_end_block(file, length)? => Completeness::Whole,
        _ => Completeness::Unproven,
    })
}

fn read_block_header(file: &mut (impl Read + Seek), position: u64) -> io::Result<(u64, [u8; 4])> {
    file.seek(SeekFrom::Start(position))?;
    let size = u64::from(u32::from_be_bytes(read_array(file)?));
    Ok((size, read_array(file)?))
}

fn ends_with_version_1_end_block(file: &mut (impl Read + Seek), length: u64) -> io::Result<bool> {
    let Some(position) = length.checked_sub(VERSION_1_END_BLOCK_BYTES) else {
        return Ok(false);
    };
    let (size, kind) = read_block_header(file, position)?;
    Ok(size == VERSION_1_END_BLOCK_BYTES && END_BLOCKS.contains(&&kind))
}

fn ends_with_version_2_end_block(file: &mut (impl Read + Seek), length: u64) -> io::Result<bool> {
    let places = length.div_ceil(VERSION_2_BLOCK_ALIGNMENT);
    for place in (places.saturating_sub(VERSION_2_PLACES_LOOKED_AT)..places).rev() {
        let position = place * VERSION_2_BLOCK_ALIGNMENT;
        if length - position < BLOCK_HEADER_BYTES {
            continue;
        }
        let (size, kind) = read_block_header(file, position)?;
        if !END_BLOCKS.contains(&&kind) {
            continue;
        }
        let end = position + size;
        let is_in_the_file = size >= BLOCK_HEADER_BYTES && end <= length;
        // Only padding may follow.
        return Ok(is_in_the_file && end.next_multiple_of(VERSION_2_BLOCK_ALIGNMENT) >= length);
    }
    Ok(false)
}
