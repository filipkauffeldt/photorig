//! A PSD or PSB keeps its metadata in the image resources, between the color mode data and the
//! layers. A save that moves no resource writes over the bytes it changes; any other writes the
//! file anew around other resources, which nothing points into by position. Every other byte stays
//! as it was.

use std::fs::{self, File};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use crate::atomic_replace::replace_file_with;
use crate::capture_time::Endian;
use crate::error::{MetaError, Result};
use crate::psir::{
    EXIF_RESOURCE, IIM_RESOURCE, NewResources, ResourceSpan, XMP_RESOURCE, block_holding,
    readable_resource_spans, resource_spans,
};
use crate::tiff::{
    ENTRY_BYTES, ENTRY_COUNT_BYTES, ENTRY_TYPE_POSITION, ENTRY_VALUE_COUNT_POSITION,
    ENTRY_VALUE_POSITION, HeldBlocks, ORIENTATION_TAG, PHOTOSHOP_TAG, SHORT_TYPE, blocks_of,
    read_directory, read_exactly_at, read_header, tag_of,
};
use crate::tiff_rewrite::{NewBlocks, Storage, rewritten_tiff, stamp_of};
use crate::xmp::{is_marked_writable, length_with_padding, packet_padded_to};

// Adobe Photoshop File Formats, "File Header": signature, version, six reserved bytes, then
// channels, height, width, depth and color mode.
const SIGNATURE: &[u8] = b"8BPS";
const PSD_VERSION: u16 = 1;
const PSB_VERSION: u16 = 2;
const VERSION_POSITION: usize = 4;
const FILE_HEADER_BYTES: u64 = 26;
// The lengths of the color mode data, the image resources and, in a PSD, the layers.
const LENGTH_BYTES: u64 = 4;
// The same document gives a PSB's layer section a length of eight bytes.
const PSB_LAYER_LENGTH_BYTES: u64 = 8;
// "Image Data" starts with its compression method.
const COMPRESSION_BYTES: u64 = 2;
// Real sections are tens of kilobytes; long histories and large thumbnails make some much larger.
const LARGEST_RESOURCE_SECTION_BYTES: u64 = 64 * 1024 * 1024;

/// The image resources section, without the length in front of it.
struct Resources {
    is_psb: bool,
    length_position: u64,
    bytes: Vec<u8>,
}

impl Resources {
    fn end(&self) -> u64 {
        self.length_position + LENGTH_BYTES + self.bytes.len() as u64
    }
}

// Bytes to write over the ones at `position` in the resources section.
struct Patch {
    position: usize,
    bytes: Vec<u8>,
}

pub(crate) struct PsdRewrite {
    old: Resources,
    new_bytes: Vec<u8>,
    old_length: u64,
    // the same change where no resource has to move for it
    patches: Option<Vec<Patch>>,
}

impl PsdRewrite {
    fn new_length(&self) -> u64 {
        self.old_length - self.old.bytes.len() as u64 + self.new_bytes.len() as u64
    }

    // The resources section as the patches leave it.
    fn overwritten_resources(&self, patches: &[Patch]) -> Vec<u8> {
        let mut resources = self.old.bytes.clone();
        for patch in patches {
            let held = resources.get_mut(patch.position..patch.position + patch.bytes.len());
            held.expect("a patch lies within the resource it was made for")
                .copy_from_slice(&patch.bytes);
        }
        resources
    }

    // the section's length and its bytes, as the new file has them
    fn new_section(&self) -> Result<Vec<u8>> {
        let length = u32::try_from(self.new_bytes.len()).map_err(|_| MetaError::PsdTooLarge)?;
        Ok([length.to_be_bytes().as_slice(), &self.new_bytes].concat())
    }
}

/// What a PSD holds; nothing for a file that is not one or is too damaged to say.
pub(crate) fn blocks_of_a_psd(psd: &mut (impl Read + Seek)) -> Result<HeldBlocks> {
    match read_resources(psd) {
        Ok(Some(resources)) => {
            blocks_in_the_resources(&resources.bytes, &readable_resource_spans(&resources.bytes))
        }
        Err(MetaError::Io(failure)) => Err(failure.into()),
        Ok(None) | Err(_) => Ok(HeldBlocks::default()),
    }
}

fn read_resources(psd: &mut (impl Read + Seek)) -> Result<Option<Resources>> {
    let Some(header) = read_exactly_at(psd, 0, FILE_HEADER_BYTES)? else {
        return Ok(None);
    };
    let version = header
        .get(VERSION_POSITION..VERSION_POSITION + 2)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u16::from_be_bytes);
    let is_psb = match version {
        Some(PSD_VERSION) => false,
        Some(PSB_VERSION) => true,
        _ => return Ok(None),
    };
    if !header.starts_with(SIGNATURE) {
        return Ok(None);
    }
    let color_mode_length = read_length(psd, FILE_HEADER_BYTES, LENGTH_BYTES)?;
    let length_position = FILE_HEADER_BYTES + LENGTH_BYTES + color_mode_length;
    let length = read_length(psd, length_position, LENGTH_BYTES)?;
    if length > LARGEST_RESOURCE_SECTION_BYTES {
        return Err(MetaError::BlockUnreadable {
            block: "Photoshop resources",
        });
    }
    let bytes = read_exactly_at(psd, length_position + LENGTH_BYTES, length)?
        .ok_or(MetaError::FileIncomplete)?;
    Ok(Some(Resources {
        is_psb,
        length_position,
        bytes,
    }))
}

fn read_length(psd: &mut (impl Read + Seek), position: u64, width: u64) -> Result<u64> {
    let bytes = read_exactly_at(psd, position, width)?.ok_or(MetaError::FileIncomplete)?;
    Ok(bytes
        .iter()
        .fold(0, |length, &byte| length << 8 | u64::from(byte)))
}

fn data_of<'a>(resources: &'a [u8], spans: &[ResourceSpan], id: u16) -> Option<&'a [u8]> {
    let span = spans.iter().find(|span| span.id == id)?;
    resources.get(span.data.clone())
}

// The EXIF resource is a TIFF of its own, whose orientation and text tags say the same again.
fn blocks_in_the_resources(resources: &[u8], spans: &[ResourceSpan]) -> Result<HeldBlocks> {
    let mut blocks = match data_of(resources, spans, EXIF_RESOURCE) {
        Some(exif) => blocks_of(&mut Cursor::new(exif))?,
        None => HeldBlocks::default(),
    };
    blocks.xmp_packet = data_of(resources, spans, XMP_RESOURCE).map(<[u8]>::to_vec);
    blocks.iim_block = data_of(resources, spans, IIM_RESOURCE).map(<[u8]>::to_vec);
    blocks.repeats.remove(&PHOTOSHOP_TAG);
    Ok(blocks)
}

/// The save `compose` asks of this PSD, or `None` when it changes nothing in it.
pub(crate) fn plan_psd_rewrite<Psd: Read + Seek>(
    psd: &mut Psd,
    compose: impl FnOnce(&mut Psd, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<Option<PsdRewrite>> {
    let old_length = psd.seek(SeekFrom::End(0))?;
    let old = read_resources(psd)?.ok_or(MetaError::PsdUnreadable)?;
    refuse_a_file_ending_inside_its_layers(psd, &old, old_length)?;
    let (spans, _) = resource_spans(&old.bytes)?;
    refuse_a_resource_held_twice(&spans)?;
    let existing = blocks_in_the_resources(&old.bytes, &spans)?;
    let new = compose(psd, &existing)?;
    if new == NewBlocks::default() {
        return Ok(None);
    }
    let patches = patches_for_an_overwrite(&old.bytes, &spans, &new);
    let new_bytes = resources_holding(&old.bytes, &spans, new)?;
    if new_bytes.len() as u64 > LARGEST_RESOURCE_SECTION_BYTES {
        return Err(MetaError::PsdTooLarge);
    }
    Ok((new_bytes != old.bytes).then_some(PsdRewrite {
        old,
        new_bytes,
        old_length,
        patches,
    }))
}

// why: a file another program is still writing ends early, and replacing it would cut it off for good
fn refuse_a_file_ending_inside_its_layers(
    psd: &mut (impl Read + Seek),
    resources: &Resources,
    file_length: u64,
) -> Result<()> {
    let width = match resources.is_psb {
        true => PSB_LAYER_LENGTH_BYTES,
        false => LENGTH_BYTES,
    };
    let layers = read_length(psd, resources.end(), width)?;
    let is_whole = layers
        .checked_add(resources.end() + width + COMPRESSION_BYTES)
        .is_some_and(|least| least <= file_length);
    match is_whole {
        true => Ok(()),
        false => Err(MetaError::FileIncomplete),
    }
}

fn refuse_a_resource_held_twice(spans: &[ResourceSpan]) -> Result<()> {
    let is_held_twice = [XMP_RESOURCE, IIM_RESOURCE, EXIF_RESOURCE]
        .into_iter()
        .any(|id| spans.iter().filter(|span| span.id == id).count() > 1);
    match is_held_twice {
        true => Err(MetaError::BlockUnreadable {
            block: "Photoshop resources",
        }),
        false => Ok(()),
    }
}

fn resources_holding(resources: &[u8], spans: &[ResourceSpan], new: NewBlocks) -> Result<Vec<u8>> {
    let held_xmp_length = data_of(resources, spans, XMP_RESOURCE).map_or(0, <[u8]>::len);
    let xmp = new.xmp_packet.as_deref().map(|packet| {
        let length = length_with_padding(packet, held_xmp_length);
        packet_padded_to(packet, length).unwrap_or_else(|| packet.to_vec())
    });
    let exif = match data_of(resources, spans, EXIF_RESOURCE) {
        Some(exif) => exif_holding(exif, &new)?,
        None => None,
    };
    block_holding(
        resources,
        &NewResources {
            xmp: xmp.as_deref(),
            iim: new.iim_block.as_deref(),
            exif: exif.as_deref(),
        },
    )
}

// Marks and turns leave every resource its length, if the packet fits where the last one was and
// the EXIF has an orientation to write over.
fn patches_for_an_overwrite(
    resources: &[u8],
    spans: &[ResourceSpan],
    new: &NewBlocks,
) -> Option<Vec<Patch>> {
    if new.iim_block.is_some() || !new.repeats.is_empty() {
        return None;
    }
    let span_of = |id| spans.iter().find(|span| span.id == id);
    let mut patches = Vec::new();
    if let (Some(turned), Some(exif)) = (new.orientation, span_of(EXIF_RESOURCE)) {
        let (byte_order, position) = orientation_in(resources.get(exif.data.clone())?)?;
        patches.push(Patch {
            position: exif.data.start + position,
            bytes: byte_order.u16_bytes(turned).to_vec(),
        });
    }
    if let Some(packet) = &new.xmp_packet {
        let held = span_of(XMP_RESOURCE)?;
        let held_packet = resources.get(held.data.clone())?;
        if !is_marked_writable(held_packet) {
            return None;
        }
        patches.push(Patch {
            position: held.data.start,
            bytes: packet_padded_to(packet, held_packet.len())?,
        });
    }
    Some(patches)
}

// Where the orientation's value sits in an EXIF block that states it once, as one SHORT.
fn orientation_in(exif: &[u8]) -> Option<(Endian, usize)> {
    let mut tiff = Cursor::new(exif);
    let header = read_header(&mut tiff).ok()??;
    let directory =
        read_directory(&mut tiff, header.byte_order, header.first_ifd_offset).ok()??;
    let byte_order = directory.byte_order;
    let mut stated = directory
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| tag_of(byte_order, entry) == Some(ORIENTATION_TAG));
    let (index, entry) = stated.next()?;
    let type_code = entry.get(ENTRY_TYPE_POSITION..ENTRY_VALUE_COUNT_POSITION)?;
    let count = entry.get(ENTRY_VALUE_COUNT_POSITION..ENTRY_VALUE_POSITION)?;
    let is_one_short = type_code == byte_order.u16_bytes(SHORT_TYPE).as_slice()
        && count == byte_order.u32_bytes(1).as_slice();
    let position = usize::try_from(directory.offset + ENTRY_COUNT_BYTES).ok()?
        + index * ENTRY_BYTES
        + ENTRY_VALUE_POSITION;
    (stated.next().is_none() && is_one_short).then_some((byte_order, position))
}

fn exif_holding(exif: &[u8], new: &NewBlocks) -> Result<Option<Vec<u8>>> {
    if new.orientation.is_none() && new.repeats.is_empty() {
        return Ok(None);
    }
    rewritten_tiff(exif, |_, _| {
        Ok(NewBlocks {
            orientation: new.orientation,
            repeats: new.repeats.clone(),
            ..NewBlocks::default()
        })
    })
}

/// Saves what `compose` asks of a PSD: over the bytes that change where no resource has to move,
/// else as a whole new file. Before writing over anything, `stand_in` is given what the file is
/// about to hold, to keep it somewhere a write cut short cannot reach.
pub(crate) fn rewrite_psd_file<Writable: Storage>(
    path: &Path,
    compose: impl FnOnce(&mut File, &HeldBlocks) -> Result<NewBlocks>,
    open_for_overwriting: impl FnOnce(&Path) -> Result<Writable>,
    stand_in: impl FnOnce(&HeldBlocks) -> Result<()>,
) -> Result<()> {
    // Two saves at once would each drop what the other added.
    static ONE_REWRITE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_REWRITE_AT_A_TIME
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let mut psd = File::open(path)?;
    let stamp_when_read = stamp_of(&psd.metadata()?);
    let Some(rewrite) = plan_psd_rewrite(&mut psd, compose)? else {
        return Ok(());
    };
    if fs::metadata(path)?.permissions().readonly() {
        return Err(MetaError::ReadOnly);
    }
    let Some(patches) = &rewrite.patches else {
        return write_a_new_copy(path, &mut psd, &rewrite, stamp_when_read);
    };
    let mut writable = open_for_overwriting(path)?;
    let overwritten = rewrite.overwritten_resources(patches);
    stand_in(&blocks_in_the_resources(
        &overwritten,
        &readable_resource_spans(&overwritten),
    )?)?;
    if stamp_of(&fs::metadata(path)?) != stamp_when_read {
        return Err(MetaError::FileChanged);
    }
    overwrite(&mut writable, &rewrite, patches, &overwritten)
}

fn overwrite(
    psd: &mut impl Storage,
    rewrite: &PsdRewrite,
    patches: &[Patch],
    overwritten: &[u8],
) -> Result<()> {
    let start = rewrite.old.length_position + LENGTH_BYTES;
    let section_length = rewrite.old.bytes.len() as u64;
    // why: another program may have saved since we read, and our bytes would land in its picture
    let is_as_read = psd.seek(SeekFrom::End(0))? == rewrite.old_length
        && read_resources(psd)?.is_some_and(|now| {
            now.length_position == rewrite.old.length_position && now.bytes == rewrite.old.bytes
        });
    if !is_as_read {
        return Err(MetaError::FileChanged);
    }
    for patch in patches {
        psd.seek(SeekFrom::Start(start + patch.position as u64))?;
        psd.write_all(&patch.bytes)?;
    }
    psd.sync()?;
    match read_exactly_at(psd, start, section_length)?.as_deref() == Some(overwritten) {
        true => Ok(()),
        false => Err(MetaError::WriteUnverified),
    }
}

// The old file stays until the new one is on disk and checked.
fn write_a_new_copy(
    path: &Path,
    psd: &mut File,
    rewrite: &PsdRewrite,
    stamp_when_read: (u64, Option<SystemTime>),
) -> Result<()> {
    refuse_a_disk_too_full(free_bytes_beside(path), rewrite.new_length())?;
    replace_file_with(path, |copy| {
        write_around_the_new_resources(psd, copy, rewrite)?;
        copy.sync_all()?;
        // why: Photoshop may have saved while we copied, and renaming over that would lose it
        if stamp_of(&fs::metadata(path)?) != stamp_when_read {
            return Err(MetaError::FileChanged);
        }
        check_that_the_copy_reads_back(copy, rewrite)
    })
}

/// A rewritten copy of a PSD held in memory, or `None` when the edit changes nothing in it.
pub(crate) fn rewritten_psd(
    psd: &[u8],
    compose: impl FnOnce(&mut Cursor<&[u8]>, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<Option<Vec<u8>>> {
    let mut source = Cursor::new(psd);
    let Some(rewrite) = plan_psd_rewrite(&mut source, compose)? else {
        return Ok(None);
    };
    let mut copy = Vec::new();
    write_around_the_new_resources(&mut source, &mut copy, &rewrite)?;
    Ok(Some(copy))
}

fn free_bytes_beside(path: &Path) -> Option<u64> {
    let target = fs::canonicalize(path).ok()?;
    fs4::available_space(target.parent()?).ok()
}

// A disk that cannot say is tried, and the write fails if it is full.
fn refuse_a_disk_too_full(free_bytes: Option<u64>, needed: u64) -> Result<()> {
    match free_bytes.is_some_and(|free| free < needed) {
        true => Err(io::Error::from(io::ErrorKind::StorageFull).into()),
        false => Ok(()),
    }
}

fn write_around_the_new_resources(
    source: &mut (impl Read + Seek),
    copy: &mut impl Write,
    rewrite: &PsdRewrite,
) -> Result<()> {
    source.seek(SeekFrom::Start(0))?;
    io::copy(&mut source.by_ref().take(rewrite.old.length_position), copy)?;
    copy.write_all(&rewrite.new_section()?)?;
    source.seek(SeekFrom::Start(rewrite.old.end()))?;
    io::copy(source, copy)?;
    Ok(())
}

fn check_that_the_copy_reads_back(copy: &mut File, rewrite: &PsdRewrite) -> Result<()> {
    let new_section = rewrite.new_section()?;
    let has_the_planned_length = copy.seek(SeekFrom::End(0))? == rewrite.new_length();
    let section = read_exactly_at(copy, rewrite.old.length_position, new_section.len() as u64)?;
    match has_the_planned_length && section == Some(new_section) {
        true => Ok(()),
        false => Err(MetaError::WriteUnverified),
    }
}

#[cfg(test)]
#[path = "psd_tests.rs"]
pub(crate) mod tests;
