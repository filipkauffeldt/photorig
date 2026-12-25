//! Changes a DNG's metadata in place: the new blocks and a new first directory go to the end of
//! the file, and only then does the header point at them. No image data or maker note moves.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use crate::capture_time::Endian;
use crate::dng::{
    BYTE_TYPE, DngBlocks, ENTRY_BYTES, ENTRY_TYPE_POSITION, ENTRY_VALUE_COUNT_POSITION,
    ENTRY_VALUE_POSITION, Entry, FIRST_IFD_OFFSET_POSITION, FirstDirectory, HEADER_BYTES,
    INLINE_VALUE_BYTES, IPTC_TAG, LARGEST_BLOCK_BYTES, ORIENTATION_TAG, XMP_TAG, blocks_in,
    read_directory, read_exactly_at, read_header, tag_of, type_bytes, value_range,
    writable_first_directory,
};
use crate::dng_complete::{PointedAt, what_a_whole_file_points_at};
use crate::error::{MetaError, Result};

/// What an edit puts in place of what the DNG holds; `None` keeps what is there.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct NewBlocks {
    pub(crate) xmp_packet: Option<Vec<u8>>,
    pub(crate) iim_block: Option<Vec<u8>>,
    pub(crate) orientation: Option<u16>,
}

pub(crate) trait DngStorage: Read + Write + Seek {
    fn sync(&mut self) -> io::Result<()>;
    fn truncate(&mut self, length: u64) -> io::Result<()>;
}

impl DngStorage for File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }

    fn truncate(&mut self, length: u64) -> io::Result<()> {
        self.set_len(length)
    }
}

impl DngStorage for Cursor<Vec<u8>> {
    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn truncate(&mut self, length: u64) -> io::Result<()> {
        self.get_mut().truncate(length as usize);
        Ok(())
    }
}

pub(crate) struct Rewrite {
    byte_order: Endian,
    old_length: u64,
    old_directory_offset: u64,
    appended: Vec<u8>,
    new_directory_offset: u32,
    expected: DngBlocks,
    replaced: Vec<Range<u64>>,
}

pub(crate) fn rewrite_dng_file(
    path: &Path,
    compose: impl FnOnce(&mut File, &DngBlocks) -> Result<NewBlocks>,
) -> Result<()> {
    // Two writers appending at once would overwrite each other's blocks.
    static ONE_REWRITE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_REWRITE_AT_A_TIME
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let mut dng = File::open(path)?;
    let stamp_when_read = stamp_of(&dng)?;
    let Some(rewrite) = plan_rewrite(&mut dng, compose)? else {
        return Ok(());
    };
    let mut writable = open_for_rewriting(path)?;
    if stamp_of(&writable)? != stamp_when_read {
        return Err(MetaError::DngChanged);
    }
    apply_rewrite(&mut writable, &rewrite)
}

/// A rewritten copy of a DNG held in memory, or `None` when the edit changes nothing in it.
pub(crate) fn rewritten_dng(
    dng: &[u8],
    compose: impl FnOnce(&mut Cursor<Vec<u8>>, &DngBlocks) -> Result<NewBlocks>,
) -> Result<Option<Vec<u8>>> {
    let mut copy = Cursor::new(dng.to_vec());
    let Some(rewrite) = plan_rewrite(&mut copy, compose)? else {
        return Ok(None);
    };
    apply_rewrite(&mut copy, &rewrite)?;
    Ok(Some(copy.into_inner()))
}

fn stamp_of(dng: &File) -> io::Result<(u64, Option<SystemTime>)> {
    let metadata = dng.metadata()?;
    Ok((metadata.len(), metadata.modified().ok()))
}

fn open_for_rewriting(path: &Path) -> Result<File> {
    if fs::metadata(path)?.permissions().readonly() {
        return Err(MetaError::DngReadOnly);
    }
    Ok(OpenOptions::new().read(true).write(true).open(path)?)
}

pub(crate) fn plan_rewrite<Dng: Read + Seek>(
    dng: &mut Dng,
    compose: impl FnOnce(&mut Dng, &DngBlocks) -> Result<NewBlocks>,
) -> Result<Option<Rewrite>> {
    let old_length = dng.seek(SeekFrom::End(0))?;
    let directory = writable_first_directory(dng)?;
    let pointed_at = what_a_whole_file_points_at(dng, &directory, old_length)?;
    refuse_a_repeated_tag_we_change(&directory)?;
    let existing = blocks_in(dng, &directory)?;
    refuse_blocks_out_of_reach(&directory, &existing)?;
    let new = compose(dng, &existing)?;
    if new == NewBlocks::default() {
        return Ok(None);
    }
    refuse_blocks_too_large_to_read_back(&new)?;
    let replaced = ranges_replaced_by(&directory, &pointed_at, &new, old_length);
    refuse_to_overwrite_image_data(&pointed_at, &replaced)?;
    let (appended, new_directory_offset) = appendage(&directory, &new, old_length)?;
    let expected = blocks_after(existing, new);
    Ok(Some(Rewrite {
        byte_order: directory.byte_order,
        old_length,
        old_directory_offset: directory.offset,
        appended,
        new_directory_offset,
        expected,
        replaced,
    }))
}

fn refuse_a_repeated_tag_we_change(directory: &FirstDirectory) -> Result<()> {
    let repeats_a_tag_we_change = [XMP_TAG, IPTC_TAG, ORIENTATION_TAG].iter().any(|&tag| {
        directory
            .entries
            .iter()
            .filter(|entry| tag_of(directory.byte_order, entry) == Some(tag))
            .count()
            > 1
    });
    match repeats_a_tag_we_change {
        true => Err(MetaError::DngDirectoryDamaged),
        false => Ok(()),
    }
}

fn refuse_blocks_out_of_reach(directory: &FirstDirectory, existing: &DngBlocks) -> Result<()> {
    if directory.entry(XMP_TAG).is_some() && existing.xmp_packet.is_none() {
        return Err(MetaError::DngBlockUnreadable { block: "XMP" });
    }
    if directory.entry(IPTC_TAG).is_some() && existing.iim_block.is_none() {
        return Err(MetaError::DngBlockUnreadable { block: "IPTC" });
    }
    Ok(())
}

fn refuse_blocks_too_large_to_read_back(new: &NewBlocks) -> Result<()> {
    let too_large = [&new.xmp_packet, &new.iim_block]
        .into_iter()
        .flatten()
        .any(|block| block.len() as u64 > LARGEST_BLOCK_BYTES);
    match too_large {
        true => Err(MetaError::DngTooLarge),
        false => Ok(()),
    }
}

fn blocks_after(mut blocks: DngBlocks, new: NewBlocks) -> DngBlocks {
    blocks.xmp_packet = new.xmp_packet.or(blocks.xmp_packet);
    blocks.iim_block = new.iim_block.map(padded_to_longs).or(blocks.iim_block);
    // only an orientation the DNG already states is ever set
    blocks.orientation = blocks
        .orientation
        .map(|held| new.orientation.unwrap_or(held));
    blocks
}

// The header pointer is rewritten and the replaced values are zeroed.
fn refuse_to_overwrite_image_data(pointed_at: &PointedAt, replaced: &[Range<u64>]) -> Result<()> {
    let header = 0..HEADER_BYTES;
    let overwrites_image_data = pointed_at.image_data.iter().any(|image_data| {
        overlap(image_data, &header) || replaced.iter().any(|range| overlap(image_data, range))
    });
    match overwrites_image_data {
        true => Err(MetaError::DngDirectoryDamaged),
        false => Ok(()),
    }
}

// The old values may be zeroed only where nothing else a directory points at lies.
fn ranges_replaced_by(
    directory: &FirstDirectory,
    pointed_at: &PointedAt,
    new: &NewBlocks,
    old_length: u64,
) -> Vec<Range<u64>> {
    let header = 0..HEADER_BYTES;
    let value_of = |entry: &Entry| value_range(directory.byte_order, entry);
    [
        (XMP_TAG, new.xmp_packet.is_some()),
        (IPTC_TAG, new.iim_block.is_some()),
    ]
    .into_iter()
    .filter(|&(_, is_replaced)| is_replaced)
    .filter_map(|(tag, _)| {
        let range = value_of(directory.entry(tag)?)?;
        let is_shared = overlap(&range, &header)
            || overlap(&range, &directory.bytes())
            || range.end > old_length
            || pointed_at
                .by_later_directories
                .iter()
                .any(|other| overlap(&range, other))
            || directory
                .entries
                .iter()
                .filter(|entry| tag_of(directory.byte_order, entry) != Some(tag))
                .filter_map(value_of)
                .any(|other| overlap(&range, &other));
        (!is_shared).then_some(range)
    })
    .collect()
}

fn overlap(one: &Range<u64>, other: &Range<u64>) -> bool {
    one.start < other.end && other.start < one.end
}

// The blocks and then the directory, each on an even offset as TIFF 6.0 asks.
fn appendage(
    directory: &FirstDirectory,
    new: &NewBlocks,
    old_length: u64,
) -> Result<(Vec<u8>, u32)> {
    let byte_order = directory.byte_order;
    let mut appended = Vec::new();
    let mut entries = directory.entries.clone();
    if let Some(packet) = &new.xmp_packet {
        let offset = append_on_an_even_offset(&mut appended, old_length, packet);
        point_entry_at(&mut entries, byte_order, XMP_TAG, packet.len(), offset)?;
    }
    if let Some(block) = &new.iim_block {
        let block = padded_to_longs(block.clone());
        let offset = append_on_an_even_offset(&mut appended, old_length, &block);
        point_entry_at(&mut entries, byte_order, IPTC_TAG, block.len(), offset)?;
    }
    if let Some(orientation) = new.orientation {
        set_inline_short(&mut entries, byte_order, ORIENTATION_TAG, orientation);
    }
    entries.sort_by_key(|entry| tag_of(byte_order, entry));

    let directory_offset = append_on_an_even_offset(&mut appended, old_length, &[]);
    let count = u16::try_from(entries.len()).map_err(|_| MetaError::DngDirectoryDamaged)?;
    appended.extend(byte_order.u16_bytes(count));
    appended.extend(entries.as_flattened());
    appended.extend(directory.next_offset);

    let new_length = old_length + appended.len() as u64;
    u32::try_from(new_length).map_err(|_| MetaError::DngTooLarge)?;
    Ok((appended, directory_offset as u32))
}

// Writers commonly type the IPTC block as LONG, whose count can only state whole longs.
fn padded_to_longs(mut block: Vec<u8>) -> Vec<u8> {
    block.resize(block.len().next_multiple_of(4), 0);
    block
}

fn append_on_an_even_offset(appended: &mut Vec<u8>, old_length: u64, block: &[u8]) -> u64 {
    if !(old_length + appended.len() as u64).is_multiple_of(2) {
        appended.push(0);
    }
    let offset = old_length + appended.len() as u64;
    appended.extend_from_slice(block);
    offset
}

fn point_entry_at(
    entries: &mut Vec<Entry>,
    byte_order: Endian,
    tag: u16,
    length: usize,
    offset: u64,
) -> Result<()> {
    debug_assert!(
        length as u64 > INLINE_VALUE_BYTES,
        "a block never fits an entry"
    );
    let position = entries
        .iter()
        .position(|entry| tag_of(byte_order, entry) == Some(tag));
    let position = position.unwrap_or_else(|| {
        entries.push(new_entry(byte_order, tag));
        entries.len() - 1
    });
    let entry = &mut entries[position];
    let type_code = [entry[ENTRY_TYPE_POSITION], entry[ENTRY_TYPE_POSITION + 1]];
    let bytes_each = type_bytes(byte_order.u16_from(type_code)).unwrap_or(1);
    if !(length as u64).is_multiple_of(bytes_each) {
        return Err(MetaError::DngDirectoryDamaged);
    }
    let count = u32::try_from(length as u64 / bytes_each).map_err(|_| MetaError::DngTooLarge)?;
    let offset = u32::try_from(offset).map_err(|_| MetaError::DngTooLarge)?;
    entry[ENTRY_VALUE_COUNT_POSITION..ENTRY_VALUE_POSITION]
        .copy_from_slice(&byte_order.u32_bytes(count));
    entry[ENTRY_VALUE_POSITION..].copy_from_slice(&byte_order.u32_bytes(offset));
    Ok(())
}

fn new_entry(byte_order: Endian, tag: u16) -> Entry {
    let mut entry = [0; ENTRY_BYTES];
    entry[..ENTRY_TYPE_POSITION].copy_from_slice(&byte_order.u16_bytes(tag));
    entry[ENTRY_TYPE_POSITION..ENTRY_VALUE_COUNT_POSITION]
        .copy_from_slice(&byte_order.u16_bytes(BYTE_TYPE));
    entry
}

fn set_inline_short(entries: &mut [Entry], byte_order: Endian, tag: u16, value: u16) {
    for entry in entries {
        if tag_of(byte_order, entry) == Some(tag) {
            entry[ENTRY_VALUE_POSITION..ENTRY_VALUE_POSITION + 2]
                .copy_from_slice(&byte_order.u16_bytes(value));
        }
    }
}

/// Until the header is rewritten the old metadata is in force, so any failure before that leaves
/// the DNG as it was.
pub(crate) fn apply_rewrite(dng: &mut impl DngStorage, rewrite: &Rewrite) -> Result<()> {
    if dng.seek(SeekFrom::End(0))? != rewrite.old_length
        || directory_offset_in(dng)? != Some(rewrite.old_directory_offset)
    {
        return Err(MetaError::DngChanged);
    }
    if let Err(failure) = append_and_check(dng, rewrite) {
        cut_off_what_was_appended(dng, rewrite);
        return Err(failure);
    }
    if let Err(failure) = point_header_at(dng, rewrite, u64::from(rewrite.new_directory_offset)) {
        put_back_a_half_written_header(dng, rewrite);
        cut_off_what_was_appended(dng, rewrite);
        return Err(failure);
    }
    // The save is done; what is left behind here is only dead bytes.
    let _ = zero_the_replaced_values(dng, rewrite);
    Ok(())
}

fn append_and_check(dng: &mut impl DngStorage, rewrite: &Rewrite) -> Result<()> {
    dng.seek(SeekFrom::Start(rewrite.old_length))?;
    dng.write_all(&rewrite.appended)?;
    dng.sync()?;
    check_that_it_reads_back(dng, rewrite)
}

fn check_that_it_reads_back(dng: &mut impl DngStorage, rewrite: &Rewrite) -> Result<()> {
    let appended_length = rewrite.appended.len() as u64;
    let has_the_planned_length =
        dng.seek(SeekFrom::End(0))? == rewrite.old_length + appended_length;
    let tail = read_exactly_at(dng, rewrite.old_length, appended_length)?;
    let new_offset = u64::from(rewrite.new_directory_offset);
    let blocks = match read_directory(dng, rewrite.byte_order, new_offset)? {
        Some(directory) => Some(blocks_in(dng, &directory)?),
        None => None,
    };
    let is_as_meant = has_the_planned_length
        && tail.as_deref() == Some(rewrite.appended.as_slice())
        && blocks.as_ref() == Some(&rewrite.expected);
    match is_as_meant {
        true => Ok(()),
        false => Err(MetaError::DngWriteUnverified),
    }
}

fn point_header_at(dng: &mut impl DngStorage, rewrite: &Rewrite, offset: u64) -> Result<()> {
    let offset = u32::try_from(offset).map_err(|_| MetaError::DngTooLarge)?;
    dng.seek(SeekFrom::Start(FIRST_IFD_OFFSET_POSITION as u64))?;
    dng.write_all(&rewrite.byte_order.u32_bytes(offset))?;
    Ok(dng.sync()?)
}

fn directory_offset_in(dng: &mut impl DngStorage) -> io::Result<Option<u64>> {
    Ok(read_header(dng)?.map(|header| header.first_ifd_offset))
}

fn put_back_a_half_written_header(dng: &mut impl DngStorage, rewrite: &Rewrite) {
    let new_offset = u64::from(rewrite.new_directory_offset);
    let is_neither = directory_offset_in(dng).is_ok_and(|offset| {
        offset.is_some_and(|offset| offset != rewrite.old_directory_offset && offset != new_offset)
    });
    if is_neither {
        let _ = point_header_at(dng, rewrite, rewrite.old_directory_offset);
    }
}

// Cuts only when the header still points at the old directory and everything past the old end
// is what this rewrite wrote.
fn cut_off_what_was_appended(dng: &mut impl DngStorage, rewrite: &Rewrite) {
    let header_is_old =
        directory_offset_in(dng).is_ok_and(|offset| offset == Some(rewrite.old_directory_offset));
    let Ok(length) = dng.seek(SeekFrom::End(0)) else {
        return;
    };
    let Some(added) = length
        .checked_sub(rewrite.old_length)
        .filter(|&added| added > 0 && added <= rewrite.appended.len() as u64)
    else {
        return;
    };
    let tail = read_exactly_at(dng, rewrite.old_length, added);
    let is_ours = tail.is_ok_and(|tail| tail.as_deref() == rewrite.appended.get(..added as usize));
    if header_is_old && is_ours && dng.truncate(rewrite.old_length).is_ok() {
        let _ = dng.sync();
    }
}

// why: a name or caption the edit removed must not travel on inside a delivered file
fn zero_the_replaced_values(dng: &mut impl DngStorage, rewrite: &Rewrite) -> io::Result<()> {
    for range in &rewrite.replaced {
        dng.seek(SeekFrom::Start(range.start))?;
        io::copy(&mut io::repeat(0).take(range.end - range.start), dng)?;
    }
    dng.sync()
}

#[cfg(test)]
#[path = "dng_rewrite_tests.rs"]
mod tests;
