use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use photorig_core::MetadataFields;

use crate::capture_time::{Endian, read_u16, read_u32};
use crate::iim::decode_iim;
use crate::paths::is_dng_path;
use crate::xml::XmlElement;
use crate::xmp::parse_xmp;

// TIFF 6.0 §2: byte order, 42 and the first IFD's offset; an IFD is a count and 12-byte entries of
// tag, type, value count and a value or, past four bytes, its offset.
const HEADER_BYTES: u64 = 8;
const TIFF_MAGIC: u16 = 42;
const MAGIC_POSITION: usize = 2;
const FIRST_IFD_OFFSET_POSITION: usize = 4;
const ENTRY_COUNT_BYTES: u64 = 2;
const ENTRY_BYTES: usize = 12;
const ENTRY_TYPE_POSITION: usize = 2;
const ENTRY_VALUE_COUNT_POSITION: usize = 4;
const ENTRY_VALUE_POSITION: usize = 8;
const INLINE_VALUE_BYTES: u64 = 4;
// Adobe DNG Specification, "XMP Metadata" and "IPTC Metadata": both are tags of the first IFD.
const XMP_TAG: u16 = 0x02BC;
const IPTC_TAG: u16 = 0x83BB;
// Adobe DNG Specification, "PreviewApplicationName": who rendered the previews.
const PREVIEW_APPLICATION_NAME_TAG: u16 = 0xC716;
const ADOBE_APPLICATION_PREFIX: &[u8] = b"Adobe";
// Camera Raw packets with masks run to a few megabytes; this bounds what one file makes us hold.
const LARGEST_BLOCK_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Default)]
pub(crate) struct DngBlocks {
    xmp_packet: Option<Vec<u8>>,
    iim_block: Option<Vec<u8>>,
    preview_application: Option<Vec<u8>>,
}

impl DngBlocks {
    // why: Adobe software bakes the crop into the previews it renders, which are what we show
    pub(crate) fn previews_are_already_cropped(&self) -> bool {
        self.preview_application
            .as_deref()
            .is_some_and(|name| name.starts_with(ADOBE_APPLICATION_PREFIX))
    }

    pub(crate) fn xmp_document(&self) -> Option<XmlElement> {
        let packet = self.xmp_packet.as_deref()?;
        parse_xmp(&String::from_utf8_lossy(packet)).ok()
    }

    pub(crate) fn iim_fields(&self) -> Option<MetadataFields> {
        decode_iim(self.iim_block.as_deref()?).ok()
    }
}

pub(crate) fn read_dng_blocks(path: &Path) -> io::Result<DngBlocks> {
    if !is_dng_path(path) {
        return Ok(DngBlocks::default());
    }
    match File::open(path) {
        Ok(mut file) => blocks_of(&mut file),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Ok(DngBlocks::default()),
        Err(failure) => Err(failure),
    }
}

fn blocks_of(dng: &mut (impl Read + Seek)) -> io::Result<DngBlocks> {
    let Some((byte_order, first_ifd_offset)) = read_header(dng)? else {
        return Ok(DngBlocks::default());
    };
    let entries = read_entries(dng, byte_order, first_ifd_offset)?;
    Ok(DngBlocks {
        xmp_packet: read_value_of_tag(dng, byte_order, &entries, XMP_TAG)?,
        iim_block: read_value_of_tag(dng, byte_order, &entries, IPTC_TAG)?,
        preview_application: read_value_of_tag(
            dng,
            byte_order,
            &entries,
            PREVIEW_APPLICATION_NAME_TAG,
        )?,
    })
}

fn read_header(dng: &mut (impl Read + Seek)) -> io::Result<Option<(Endian, u64)>> {
    let Some(header) = read_exactly_at(dng, 0, HEADER_BYTES)? else {
        return Ok(None);
    };
    let Some(byte_order) = Endian::of(&header) else {
        return Ok(None);
    };
    let is_tiff = read_u16(&header, byte_order, MAGIC_POSITION) == Some(TIFF_MAGIC);
    let first_ifd_offset = read_u32(&header, byte_order, FIRST_IFD_OFFSET_POSITION);
    Ok(first_ifd_offset
        .filter(|_| is_tiff)
        .map(|offset| (byte_order, u64::from(offset))))
}

fn read_entries(
    dng: &mut (impl Read + Seek),
    byte_order: Endian,
    ifd_offset: u64,
) -> io::Result<Vec<u8>> {
    let Some(count_bytes) = read_exactly_at(dng, ifd_offset, ENTRY_COUNT_BYTES)? else {
        return Ok(Vec::new());
    };
    let count = read_u16(&count_bytes, byte_order, 0).unwrap_or_default();
    let table_bytes = u64::from(count) * ENTRY_BYTES as u64;
    let table = read_exactly_at(dng, ifd_offset + ENTRY_COUNT_BYTES, table_bytes)?;
    Ok(table.unwrap_or_default())
}

fn read_value_of_tag(
    dng: &mut (impl Read + Seek),
    byte_order: Endian,
    entries: &[u8],
    tag: u16,
) -> io::Result<Option<Vec<u8>>> {
    let (entries, _) = entries.as_chunks::<ENTRY_BYTES>();
    let Some(entry) = entries
        .iter()
        .find(|entry| read_u16(*entry, byte_order, 0) == Some(tag))
    else {
        return Ok(None);
    };
    let Some(length) = value_length(byte_order, entry) else {
        return Ok(None);
    };
    if length <= INLINE_VALUE_BYTES {
        let inline = entry.get(ENTRY_VALUE_POSITION..ENTRY_VALUE_POSITION + length as usize);
        return Ok(inline.map(<[u8]>::to_vec));
    }
    match read_u32(entry, byte_order, ENTRY_VALUE_POSITION) {
        Some(offset) => read_exactly_at(dng, u64::from(offset), length),
        None => Ok(None),
    }
}

fn value_length(byte_order: Endian, entry: &[u8]) -> Option<u64> {
    // TIFF 6.0 §2 types BYTE, ASCII, SHORT, LONG and UNDEFINED; writers store IPTC as LONG too.
    let type_bytes = match read_u16(entry, byte_order, ENTRY_TYPE_POSITION)? {
        1 | 2 | 7 => 1,
        3 => 2,
        4 => 4,
        _ => return None,
    };
    let count = read_u32(entry, byte_order, ENTRY_VALUE_COUNT_POSITION)?;
    Some(u64::from(count) * type_bytes).filter(|&length| length <= LARGEST_BLOCK_BYTES)
}

// Allocates only for bytes the file has, so a damaged length costs nothing.
fn read_exactly_at(
    dng: &mut (impl Read + Seek),
    offset: u64,
    length: u64,
) -> io::Result<Option<Vec<u8>>> {
    dng.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    Read::by_ref(dng).take(length).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 == length).then_some(bytes))
}

#[cfg(test)]
#[path = "dng_tests.rs"]
mod tests;
