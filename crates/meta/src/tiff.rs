use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use photorig_core::MetadataFields;

use crate::capture_time::{Endian, read_u16, read_u32};
use crate::error::{MetaError, Result};
use crate::iim::decode_iim;
use crate::paths::{is_dng_path, is_tiff_path};
use crate::psir::{IIM_RESOURCE, resource_spans};
use crate::xml::{XmlElement, parse_document_keeping_everything};
use crate::xmp::parse_xmp;

// TIFF 6.0 §2: byte order, 42 and the first IFD's offset; an IFD is a count, 12-byte entries of
// tag, type, value count and a value or, past four bytes, its offset, and the next IFD's offset.
pub(crate) const HEADER_BYTES: u64 = 8;
pub(crate) const TIFF_MAGIC: u16 = 42;
// BigTIFF, whose offsets are eight bytes long
const BIG_TIFF_MAGIC: u16 = 43;
const MAGIC_POSITION: usize = 2;
pub(crate) const FIRST_IFD_OFFSET_POSITION: usize = 4;
pub(crate) const ENTRY_COUNT_BYTES: u64 = 2;
pub(crate) const ENTRY_BYTES: usize = 12;
pub(crate) const NEXT_IFD_OFFSET_BYTES: u64 = 4;
pub(crate) const ENTRY_TYPE_POSITION: usize = 2;
pub(crate) const ENTRY_VALUE_COUNT_POSITION: usize = 4;
pub(crate) const ENTRY_VALUE_POSITION: usize = 8;
pub(crate) const INLINE_VALUE_BYTES: u64 = 4;
pub(crate) const BYTE_TYPE: u16 = 1;
pub(crate) const ASCII_TYPE: u16 = 2;
pub(crate) const UNDEFINED_TYPE: u16 = 7;
// A read takes a fraction of a save, so losing three in a row means the file is not settling.
const READ_ATTEMPTS: usize = 3;
pub(crate) const SHORT_TYPE: u16 = 3;
// Adobe DNG Specification, "XMP Metadata" and "IPTC Metadata": both are tags of the first IFD.
pub(crate) const XMP_TAG: u16 = 0x02BC;
pub(crate) const IPTC_TAG: u16 = 0x83BB;
// TIFF 6.0, "Orientation": values 1 to 8.
pub(crate) const ORIENTATION_TAG: u16 = 0x0112;
const ORIENTATIONS: std::ops::RangeInclusive<u16> = 1..=8;
// TIFF 6.0 "ImageDescription", "Artist" and "Copyright"; Photoshop's resources as ExifTool's EXIF
// tags page numbers them. Each says again what the XMP and IPTC say.
pub(crate) const DESCRIPTION_TAG: u16 = 0x010E;
pub(crate) const ARTIST_TAG: u16 = 0x013B;
pub(crate) const COPYRIGHT_TAG: u16 = 0x8298;
pub(crate) const PHOTOSHOP_TAG: u16 = 0x8649;
pub(crate) const REPEATING_TAGS: [u16; 4] =
    [DESCRIPTION_TAG, ARTIST_TAG, COPYRIGHT_TAG, PHOTOSHOP_TAG];
// Adobe DNG Specification, "PreviewApplicationName": who rendered the previews.
const PREVIEW_APPLICATION_NAME_TAG: u16 = 0xC716;
// The same, "PreviewSettingsDigest" and "PreviewDateTime": with what, and when.
const PREVIEW_SETTINGS_DIGEST_TAG: u16 = 0xC719;
const PREVIEW_DATE_TIME_TAG: u16 = 0xC71B;
const ADOBE_APPLICATION_PREFIX: &[u8] = b"Adobe";
// Camera Raw packets with masks run to a few megabytes; this bounds what one file makes us hold.
pub(crate) const LARGEST_BLOCK_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) type Entry = [u8; ENTRY_BYTES];

/// The repeating tags a directory holds; `None` for a value that cannot be read.
pub(crate) type Repeats = BTreeMap<u16, Option<Vec<u8>>>;

/// The TIFF files that take their metadata inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Dng,
    Tiff,
}

impl FileKind {
    pub(crate) fn of(path: &Path) -> Option<Self> {
        if is_dng_path(path) {
            Some(Self::Dng)
        } else {
            is_tiff_path(path).then_some(Self::Tiff)
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FirstDirectory {
    pub(crate) byte_order: Endian,
    pub(crate) offset: u64,
    pub(crate) entries: Vec<Entry>,
    pub(crate) next_offset: [u8; NEXT_IFD_OFFSET_BYTES as usize],
}

impl FirstDirectory {
    pub(crate) fn entry(&self, tag: u16) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| tag_of(self.byte_order, entry) == Some(tag))
    }

    pub(crate) fn bytes(&self) -> Range<u64> {
        let length = ENTRY_COUNT_BYTES
            + self.entries.len() as u64 * ENTRY_BYTES as u64
            + NEXT_IFD_OFFSET_BYTES;
        self.offset..self.offset + length
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct HeldBlocks {
    pub(crate) xmp_packet: Option<Vec<u8>>,
    pub(crate) iim_block: Option<Vec<u8>>,
    pub(crate) orientation: Option<u16>,
    pub(crate) repeats: Repeats,
    preview_application: Option<Vec<u8>>,
    preview_settings_digest: Option<Vec<u8>>,
    preview_date_time: Option<Vec<u8>>,
}

impl HeldBlocks {
    pub(crate) fn previews_are_adobes(&self) -> bool {
        self.preview_application
            .as_deref()
            .is_some_and(|name| name.starts_with(ADOBE_APPLICATION_PREFIX))
    }

    /// What tells one rendering of the previews from the next, where the file says.
    pub(crate) fn preview_rendering(&self) -> Option<String> {
        let digest = self.preview_settings_digest.as_deref().unwrap_or_default();
        let date_time = self.preview_date_time.as_deref().unwrap_or_default();
        let date_time = String::from_utf8_lossy(date_time);
        let date_time = date_time.trim_matches(['\0', ' ']);
        let is_told = !digest.is_empty() || !date_time.is_empty();
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        is_told.then(|| format!("{digest} {date_time}"))
    }

    pub(crate) fn xmp_document(&self) -> Option<XmlElement> {
        let packet = self.xmp_packet.as_deref()?;
        parse_xmp(&String::from_utf8_lossy(packet)).ok()
    }

    /// The IPTC block in force. A TIFF without its own tag may still have one among Photoshop's
    /// resources, which DNG readers do not look at.
    pub(crate) fn iim(&self, kind: FileKind) -> Option<&[u8]> {
        match kind {
            FileKind::Dng => self.iim_block.as_deref(),
            FileKind::Tiff => self
                .iim_block
                .as_deref()
                .or_else(|| self.iim_among_photoshop_resources()),
        }
    }

    fn iim_among_photoshop_resources(&self) -> Option<&[u8]> {
        let resources = self.repeats.get(&PHOTOSHOP_TAG)?.as_deref()?;
        let (spans, _) = resource_spans(resources).ok()?;
        let held = spans.iter().find(|span| span.id == IIM_RESOURCE)?;
        resources.get(held.data.clone())
    }

    pub(crate) fn iim_fields(&self, kind: FileKind) -> Option<MetadataFields> {
        decode_iim(self.iim(kind)?).ok()
    }

    /// The packet as a rewrite needs it: an error rather than anything a rewrite would lose.
    pub(crate) fn whole_xmp_document(&self) -> Result<Option<XmlElement>> {
        let unreadable = || MetaError::BlockUnreadable { block: "XMP" };
        let Some(packet) = self.xmp_packet.as_deref() else {
            return Ok(None);
        };
        let padding = packet.iter().rev().take_while(|&&byte| byte == 0).count();
        let text = std::str::from_utf8(&packet[..packet.len() - padding])
            .ok()
            .filter(|text| !text.contains('\0'))
            .ok_or_else(unreadable)?;
        if text.trim().is_empty() {
            return Ok(None);
        }
        parse_document_keeping_everything(text)
            .map(Some)
            .map_err(|_| unreadable())
    }
}

pub(crate) fn read_held_blocks(path: &Path) -> Result<HeldBlocks> {
    if FileKind::of(path).is_none() {
        return Ok(HeldBlocks::default());
    }
    match File::open(path) {
        Ok(mut file) => blocks_of(&mut file),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Ok(HeldBlocks::default()),
        Err(failure) => Err(failure.into()),
    }
}

// why: a save can repoint the header and zero the old blocks mid-read, and reading takes no lock
pub(crate) fn blocks_of(tiff: &mut (impl Read + Seek)) -> Result<HeldBlocks> {
    for _ in 0..READ_ATTEMPTS {
        let header = read_header(tiff)?;
        let blocks = blocks_under(tiff, header.as_ref())?;
        let header_now = read_header(tiff)?;
        if first_ifd_offset_of(header_now) == first_ifd_offset_of(header) {
            return Ok(blocks);
        }
    }
    Err(MetaError::FileKeptChanging)
}

fn first_ifd_offset_of(header: Option<Header>) -> Option<u64> {
    header.map(|header| header.first_ifd_offset)
}

fn blocks_under(tiff: &mut (impl Read + Seek), header: Option<&Header>) -> io::Result<HeldBlocks> {
    let Some(header) = header else {
        return Ok(HeldBlocks::default());
    };
    if header.magic != TIFF_MAGIC {
        return Ok(HeldBlocks::default());
    }
    match read_directory(tiff, header.byte_order, header.first_ifd_offset)? {
        Some(directory) => blocks_in(tiff, &directory),
        None => Ok(HeldBlocks::default()),
    }
}

pub(crate) struct Header {
    pub(crate) byte_order: Endian,
    magic: u16,
    pub(crate) first_ifd_offset: u64,
}

pub(crate) fn read_header(tiff: &mut (impl Read + Seek)) -> io::Result<Option<Header>> {
    let Some(header) = read_exactly_at(tiff, 0, HEADER_BYTES)? else {
        return Ok(None);
    };
    let Some(byte_order) = Endian::of(&header) else {
        return Ok(None);
    };
    let magic = read_u16(&header, byte_order, MAGIC_POSITION);
    let first_ifd_offset = read_u32(&header, byte_order, FIRST_IFD_OFFSET_POSITION);
    Ok(magic.zip(first_ifd_offset).map(|(magic, offset)| Header {
        byte_order,
        magic,
        first_ifd_offset: u64::from(offset),
    }))
}

/// The first directory of a TIFF we can write to, naming why when we cannot.
pub(crate) fn writable_first_directory(tiff: &mut (impl Read + Seek)) -> Result<FirstDirectory> {
    let header = read_header(tiff)?.ok_or(MetaError::TiffDirectoryDamaged)?;
    match header.magic {
        TIFF_MAGIC if header.first_ifd_offset >= HEADER_BYTES => {
            read_directory(tiff, header.byte_order, header.first_ifd_offset)?
                .ok_or(MetaError::FileIncomplete)
                .and_then(refuse_an_empty_directory)
        }
        BIG_TIFF_MAGIC => Err(MetaError::BigTiff),
        _ => Err(MetaError::TiffDirectoryDamaged),
    }
}

fn refuse_an_empty_directory(directory: FirstDirectory) -> Result<FirstDirectory> {
    match directory.entries.is_empty() {
        true => Err(MetaError::TiffDirectoryDamaged),
        false => Ok(directory),
    }
}

pub(crate) fn read_directory(
    tiff: &mut (impl Read + Seek),
    byte_order: Endian,
    offset: u64,
) -> io::Result<Option<FirstDirectory>> {
    if offset < HEADER_BYTES {
        return Ok(None);
    }
    let Some(count_bytes) = read_exactly_at(tiff, offset, ENTRY_COUNT_BYTES)? else {
        return Ok(None);
    };
    let count = read_u16(&count_bytes, byte_order, 0).unwrap_or_default();
    let table_bytes = u64::from(count) * ENTRY_BYTES as u64;
    let Some(table) = read_exactly_at(
        tiff,
        offset + ENTRY_COUNT_BYTES,
        table_bytes + NEXT_IFD_OFFSET_BYTES,
    )?
    else {
        return Ok(None);
    };
    let (entries, rest) = table.as_chunks::<ENTRY_BYTES>();
    Ok(rest.try_into().ok().map(|next_offset| FirstDirectory {
        byte_order,
        offset,
        entries: entries.to_vec(),
        next_offset,
    }))
}

pub(crate) fn blocks_in(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
) -> io::Result<HeldBlocks> {
    Ok(HeldBlocks {
        xmp_packet: read_value_of_tag(tiff, directory, XMP_TAG)?,
        iim_block: read_value_of_tag(tiff, directory, IPTC_TAG)?,
        preview_application: read_value_of_tag(tiff, directory, PREVIEW_APPLICATION_NAME_TAG)?,
        preview_settings_digest: read_value_of_tag(tiff, directory, PREVIEW_SETTINGS_DIGEST_TAG)?,
        preview_date_time: read_value_of_tag(tiff, directory, PREVIEW_DATE_TIME_TAG)?,
        orientation: directory
            .entry(ORIENTATION_TAG)
            .and_then(|entry| inline_orientation(directory.byte_order, entry)),
        repeats: repeats_in(tiff, directory)?,
    })
}

fn repeats_in(tiff: &mut (impl Read + Seek), directory: &FirstDirectory) -> io::Result<Repeats> {
    let mut repeats = Repeats::new();
    for tag in REPEATING_TAGS {
        if directory.entry(tag).is_some() {
            repeats.insert(tag, read_value_of_tag(tiff, directory, tag)?);
        }
    }
    Ok(repeats)
}

fn inline_orientation(byte_order: Endian, entry: &Entry) -> Option<u16> {
    let is_one_short = read_u16(entry, byte_order, ENTRY_TYPE_POSITION) == Some(SHORT_TYPE)
        && read_u32(entry, byte_order, ENTRY_VALUE_COUNT_POSITION) == Some(1);
    read_u16(entry, byte_order, ENTRY_VALUE_POSITION)
        .filter(|value| is_one_short && ORIENTATIONS.contains(value))
}

fn read_value_of_tag(
    tiff: &mut (impl Read + Seek),
    directory: &FirstDirectory,
    tag: u16,
) -> io::Result<Option<Vec<u8>>> {
    let byte_order = directory.byte_order;
    let Some(entry) = directory.entry(tag) else {
        return Ok(None);
    };
    let Some(length) =
        value_length(byte_order, entry).filter(|&length| length <= LARGEST_BLOCK_BYTES)
    else {
        return Ok(None);
    };
    if length <= INLINE_VALUE_BYTES {
        let inline = entry.get(ENTRY_VALUE_POSITION..ENTRY_VALUE_POSITION + length as usize);
        return Ok(inline.map(<[u8]>::to_vec));
    }
    match read_u32(entry, byte_order, ENTRY_VALUE_POSITION) {
        Some(offset) => read_exactly_at(tiff, u64::from(offset), length),
        None => Ok(None),
    }
}

pub(crate) fn tag_of(byte_order: Endian, entry: &Entry) -> Option<u16> {
    read_u16(entry, byte_order, 0)
}

/// Where an entry keeps a value too long to sit in the entry itself.
pub(crate) fn value_range(byte_order: Endian, entry: &Entry) -> Option<Range<u64>> {
    let length = value_length(byte_order, entry).filter(|&length| length > INLINE_VALUE_BYTES)?;
    let offset = u64::from(read_u32(entry, byte_order, ENTRY_VALUE_POSITION)?);
    Some(offset..offset.checked_add(length)?)
}

// TIFF 6.0 §2: the bytes one value of each type takes.
pub(crate) fn type_bytes(type_code: u16) -> Option<u64> {
    match type_code {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

fn value_length(byte_order: Endian, entry: &Entry) -> Option<u64> {
    let bytes_each = type_bytes(read_u16(entry, byte_order, ENTRY_TYPE_POSITION)?)?;
    let count = read_u32(entry, byte_order, ENTRY_VALUE_COUNT_POSITION)?;
    u64::from(count).checked_mul(bytes_each)
}

// Allocates only for bytes the file has, so a damaged length costs nothing.
pub(crate) fn read_exactly_at(
    tiff: &mut (impl Read + Seek),
    offset: u64,
    length: u64,
) -> io::Result<Option<Vec<u8>>> {
    tiff.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    Read::by_ref(tiff).take(length).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 == length).then_some(bytes))
}

#[cfg(test)]
#[path = "tiff_tests.rs"]
pub(crate) mod tests;
