//! A PNG keeps its XMP in a text chunk of its own and its camera data in another. A save writes
//! the file anew around those two, and every other byte stays as it was.

use std::fs::{self, File};
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

use crate::atomic_replace::replace_with_a_checked_copy;
use crate::error::{MetaError, Result};
use crate::tiff::{HeldBlocks, LARGEST_BLOCK_BYTES, PHOTOSHOP_TAG, blocks_of, read_exactly_at};
use crate::tiff_rewrite::{NewBlocks, rewritten_exif, stamp_of};
use crate::xmp::{length_with_padding, packet_padded_to};

// PNG §5: a signature, then chunks of a data length, a type, the data and a CRC of type and data.
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const CHUNK_HEADER_BYTES: u64 = 8;
const CRC_BYTES: u64 = 4;
// PNG §5.3
const LONGEST_CHUNK_BYTES: u64 = i32::MAX as u64;
// Writers cut picture data into chunks of kilobytes, so real files stay far below this.
const MOST_CHUNKS: usize = 1 << 22;
// XMP Specification Part 3, "PNG"
const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp\0";
// An iTXt chunk after its keyword: not compressed, no language, no translated keyword. Adobe's
// reader sees no other form.
const XMP_TEXT_HEADER: &[u8] = b"XML:com.adobe.xmp\0\0\0\0\0";
// Picture data comes in chunks of kilobytes: reading ahead makes the walk over them one pass
// through the file, not a seek for each.
const WALK_BUFFER_BYTES: usize = 64 * 1024;
// PNG §10.1: the only compression method, deflate in a zlib stream.
const DEFLATE: u8 = 0;

// From the length in front of a chunk to the CRC behind it.
#[derive(Clone, Copy)]
struct Chunk {
    kind: [u8; 4],
    position: u64,
    data_length: u64,
}

impl Chunk {
    fn end(&self) -> u64 {
        self.position + CHUNK_HEADER_BYTES + self.data_length + CRC_BYTES
    }

    fn bytes(&self) -> Range<u64> {
        self.position..self.end()
    }
}

// The chunks a save cares about; of each kind no more than tells one from several.
#[derive(Default)]
struct Layout {
    header_end: u64,
    has_picture_data: bool,
    xmp: Vec<Chunk>,
    exif: Vec<Chunk>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Walk {
    // A save needs every chunk and a whole file.
    ToTheEnd,
    // XMP in front of the picture is all a reader takes, so the picture need not be passed.
    UntilTheXmpIsFound,
}

// New bytes in place of a range of the old file.
struct Splice {
    replaced: Range<u64>,
    bytes: Vec<u8>,
}

pub(crate) struct PngRewrite {
    // in the order of the file, none overlapping
    splices: Vec<Splice>,
    old_length: u64,
}

impl PngRewrite {
    fn new_length(&self) -> u64 {
        self.splices.iter().fold(self.old_length, |length, splice| {
            length - (splice.replaced.end - splice.replaced.start) + splice.bytes.len() as u64
        })
    }
}

/// What a PNG holds, as far as it can be read; nothing for a file that is not one.
pub(crate) fn blocks_of_a_png(png: &mut (impl Read + Seek)) -> Result<HeldBlocks> {
    let mut layout = Layout::default();
    // what was found before any damage still reads
    if let Err(MetaError::Io(failure)) = walk_chunks(png, &mut layout, Walk::UntilTheXmpIsFound) {
        return Err(failure.into());
    }
    let mut blocks = exif_blocks(png, &layout).unwrap_or_default();
    blocks.xmp_packet = xmp_packet_in(png, &layout).unwrap_or_default();
    Ok(blocks)
}

fn walk_chunks(png: &mut (impl Read + Seek), layout: &mut Layout, walk: Walk) -> Result<()> {
    let file_length = png.seek(SeekFrom::End(0))?;
    png.seek(SeekFrom::Start(0))?;
    let mut png = BufReader::with_capacity(WALK_BUFFER_BYTES, png);
    let signature = read_array::<{ SIGNATURE.len() }>(&mut png)?;
    if signature.as_ref().map(|start| &start[..]) != Some(SIGNATURE) {
        return Err(MetaError::PngUnreadable);
    }
    let mut position = SIGNATURE.len() as u64;
    for number in 0..MOST_CHUNKS {
        let chunk = read_chunk_header(&mut png, position, file_length)?;
        if (number == 0) != (&chunk.kind == b"IHDR") {
            return Err(MetaError::PngUnreadable);
        }
        let mut bytes_of_data_read = 0;
        match &chunk.kind {
            b"IHDR" => layout.header_end = chunk.end(),
            b"IDAT" if walk == Walk::UntilTheXmpIsFound && !layout.xmp.is_empty() => return Ok(()),
            b"IDAT" => layout.has_picture_data = true,
            b"eXIf" => keep_up_to_two(&mut layout.exif, chunk),
            b"iTXt" | b"tEXt" | b"zTXt" if chunk.data_length >= XMP_KEYWORD.len() as u64 => {
                if read_array::<{ XMP_KEYWORD.len() }>(&mut png)?
                    .as_ref()
                    .map(|key| &key[..])
                    == Some(XMP_KEYWORD)
                {
                    keep_up_to_two(&mut layout.xmp, chunk);
                }
                bytes_of_data_read = XMP_KEYWORD.len() as u64;
            }
            b"IEND" if layout.has_picture_data => return Ok(()),
            b"IEND" => return Err(MetaError::PngUnreadable),
            _ => {}
        }
        let rest_of_the_chunk = chunk.data_length - bytes_of_data_read + CRC_BYTES;
        png.seek_relative(rest_of_the_chunk as i64)?;
        position = chunk.end();
    }
    Err(MetaError::PngUnreadable)
}

// `None` where the file ends first.
fn read_array<const LENGTH: usize>(png: &mut impl Read) -> Result<Option<[u8; LENGTH]>> {
    let mut bytes = [0; LENGTH];
    match png.read_exact(&mut bytes) {
        Ok(()) => Ok(Some(bytes)),
        Err(failure) if failure.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(failure) => Err(failure.into()),
    }
}

fn read_chunk_header(png: &mut impl Read, position: u64, file_length: u64) -> Result<Chunk> {
    let length = read_array(png)?.ok_or(MetaError::FileIncomplete)?;
    let kind = read_array(png)?.ok_or(MetaError::FileIncomplete)?;
    let chunk = Chunk {
        kind,
        position,
        data_length: u64::from(u32::from_be_bytes(length)),
    };
    if chunk.data_length > LONGEST_CHUNK_BYTES {
        return Err(MetaError::PngUnreadable);
    }
    match chunk.end() <= file_length {
        true => Ok(chunk),
        false => Err(MetaError::FileIncomplete),
    }
}

fn keep_up_to_two(chunks: &mut Vec<Chunk>, chunk: Chunk) {
    if chunks.len() < 2 {
        chunks.push(chunk);
    }
}

fn read_data(png: &mut (impl Read + Seek), chunk: &Chunk, block: &'static str) -> Result<Vec<u8>> {
    if chunk.data_length > LARGEST_BLOCK_BYTES {
        return Err(MetaError::BlockUnreadable { block });
    }
    read_exactly_at(png, chunk.position + CHUNK_HEADER_BYTES, chunk.data_length)?
        .ok_or(MetaError::FileIncomplete)
}

// The EXIF chunk is a TIFF of its own, whose orientation and text tags say the same again.
fn exif_blocks(png: &mut (impl Read + Seek), layout: &Layout) -> Result<HeldBlocks> {
    let Some(chunk) = layout.exif.first() else {
        return Ok(HeldBlocks::default());
    };
    let mut blocks = blocks_of(&mut Cursor::new(read_data(png, chunk, "EXIF")?))?;
    blocks.xmp_packet = None;
    blocks.iim_block = None;
    blocks.repeats.remove(&PHOTOSHOP_TAG);
    Ok(blocks)
}

fn xmp_packet_in(png: &mut (impl Read + Seek), layout: &Layout) -> Result<Option<Vec<u8>>> {
    let Some(chunk) = layout.xmp.first() else {
        return Ok(None);
    };
    let data = read_data(png, chunk, "XMP")?;
    let packet = packet_in_text_chunk(chunk.kind, &data);
    packet
        .map(Some)
        .ok_or(MetaError::BlockUnreadable { block: "XMP" })
}

// PNG §11.3.3: what follows the keyword differs between the three kinds of text chunk.
fn packet_in_text_chunk(kind: [u8; 4], data: &[u8]) -> Option<Vec<u8>> {
    let after_keyword = data.strip_prefix(XMP_KEYWORD)?;
    match &kind {
        b"tEXt" => Some(after_keyword.to_vec()),
        b"zTXt" => inflated(after_keyword.strip_prefix(&[DEFLATE])?),
        _ => {
            let (&[is_compressed, method], rest) = after_keyword.split_first_chunk()?;
            // the language tag and the translated keyword, each ended by a zero
            let text = rest.splitn(3, |&byte| byte == 0).nth(2)?;
            match is_compressed {
                0 => Some(text.to_vec()),
                _ if method == DEFLATE => inflated(text),
                _ => None,
            }
        }
    }
}

fn inflated(compressed: &[u8]) -> Option<Vec<u8>> {
    decompress_to_vec_zlib_with_limit(compressed, LARGEST_BLOCK_BYTES as usize).ok()
}

/// The save `compose` asks of this PNG, or `None` when it changes nothing in it.
pub(crate) fn plan_png_rewrite<Png: Read + Seek>(
    png: &mut Png,
    compose: impl FnOnce(&mut Png, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<Option<PngRewrite>> {
    let old_length = png.seek(SeekFrom::End(0))?;
    let mut layout = Layout::default();
    walk_chunks(png, &mut layout, Walk::ToTheEnd)?;
    refuse_a_chunk_held_twice(&layout)?;
    let mut existing = exif_blocks(png, &layout)?;
    existing.xmp_packet = xmp_packet_in(png, &layout)?;
    let held_packet_length = existing.xmp_packet.as_ref().map_or(0, Vec::len);
    let new = compose(png, &existing)?;
    debug_assert!(new.iim_block.is_none(), "a PNG gets no IPTC block");

    let mut splices = match &new.xmp_packet {
        Some(packet) => xmp_splices(&layout, packet, held_packet_length),
        None => Vec::new(),
    };
    splices.extend(exif_splice(png, &layout, &new)?);
    splices.sort_by_key(|splice| (splice.replaced.start, splice.replaced.end));
    Ok((!splices.is_empty()).then_some(PngRewrite {
        splices,
        old_length,
    }))
}

fn refuse_a_chunk_held_twice(layout: &Layout) -> Result<()> {
    for (chunks, block) in [(&layout.xmp, "XMP"), (&layout.exif, "EXIF")] {
        if chunks.len() > 1 {
            return Err(MetaError::BlockUnreadable { block });
        }
    }
    Ok(())
}

// why: Adobe's reader takes a file's first iTXt chunk for the XMP, whatever its keyword, so ours
// goes right after the header
fn xmp_splices(layout: &Layout, packet: &[u8], held_packet_length: usize) -> Vec<Splice> {
    let length = length_with_padding(packet, held_packet_length);
    let padded = packet_padded_to(packet, length).unwrap_or_else(|| packet.to_vec());
    let put_in = Splice {
        replaced: layout.header_end..layout.header_end,
        bytes: chunk_of(*b"iTXt", &[XMP_TEXT_HEADER, &padded].concat()),
    };
    let taken_out = layout.xmp.first().map(|held| Splice {
        replaced: held.bytes(),
        bytes: Vec::new(),
    });
    [put_in].into_iter().chain(taken_out).collect()
}

// Only a chunk that is there is changed: a PNG without camera data gets none.
fn exif_splice(
    png: &mut (impl Read + Seek),
    layout: &Layout,
    new: &NewBlocks,
) -> Result<Option<Splice>> {
    let Some(held) = layout.exif.first() else {
        return Ok(None);
    };
    let exif = rewritten_exif(&read_data(png, held, "EXIF")?, new)?;
    Ok(exif.map(|exif| Splice {
        replaced: held.bytes(),
        bytes: chunk_of(*b"eXIf", &exif),
    }))
}

fn chunk_of(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).expect("metadata is far shorter than a chunk can be");
    let mut checksum = crc32fast::Hasher::new();
    checksum.update(&kind);
    checksum.update(data);
    [
        &length.to_be_bytes()[..],
        &kind,
        data,
        &checksum.finalize().to_be_bytes(),
    ]
    .concat()
}

/// Saves what `compose` asks of a PNG as a whole new file.
pub(crate) fn rewrite_png_file(
    path: &Path,
    compose: impl FnOnce(&mut File, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<()> {
    // Two saves at once would each drop what the other added.
    static ONE_REWRITE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_REWRITE_AT_A_TIME
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let mut png = File::open(path)?;
    let stamp_when_read = stamp_of(&png.metadata()?);
    let Some(rewrite) = plan_png_rewrite(&mut png, compose)? else {
        return Ok(());
    };
    if fs::metadata(path)?.permissions().readonly() {
        return Err(MetaError::ReadOnly);
    }
    replace_with_a_checked_copy(
        path,
        rewrite.new_length(),
        stamp_when_read,
        |copy| write_spliced(&mut png, copy, &rewrite),
        |copy| check_that_the_copy_reads_back(copy, &rewrite),
    )
}

/// A rewritten copy of a PNG held in memory, or `None` when the edit changes nothing in it.
pub(crate) fn rewritten_png(
    png: &[u8],
    compose: impl FnOnce(&mut Cursor<&[u8]>, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<Option<Vec<u8>>> {
    let mut source = Cursor::new(png);
    let Some(rewrite) = plan_png_rewrite(&mut source, compose)? else {
        return Ok(None);
    };
    let mut copy = Vec::new();
    write_spliced(&mut source, &mut copy, &rewrite)?;
    Ok(Some(copy))
}

fn write_spliced(
    source: &mut (impl Read + Seek),
    copy: &mut impl Write,
    rewrite: &PngRewrite,
) -> Result<()> {
    let mut copied_to = 0;
    for splice in &rewrite.splices {
        source.seek(SeekFrom::Start(copied_to))?;
        io::copy(
            &mut source.by_ref().take(splice.replaced.start - copied_to),
            copy,
        )?;
        copy.write_all(&splice.bytes)?;
        copied_to = splice.replaced.end;
    }
    source.seek(SeekFrom::Start(copied_to))?;
    io::copy(source, copy)?;
    Ok(())
}

fn check_that_the_copy_reads_back(copy: &mut File, rewrite: &PngRewrite) -> Result<()> {
    if copy.seek(SeekFrom::End(0))? != rewrite.new_length() {
        return Err(MetaError::WriteUnverified);
    }
    let (mut removed, mut added) = (0, 0);
    for splice in &rewrite.splices {
        let position = splice.replaced.start + added - removed;
        let written = read_exactly_at(copy, position, splice.bytes.len() as u64)?;
        if written.as_deref() != Some(&splice.bytes[..]) {
            return Err(MetaError::WriteUnverified);
        }
        removed += splice.replaced.end - splice.replaced.start;
        added += splice.bytes.len() as u64;
    }
    Ok(())
}

#[cfg(test)]
#[path = "png_tests.rs"]
mod tests;
