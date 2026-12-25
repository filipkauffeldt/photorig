//! Changes a TIFF's metadata in place (a DNG is one): the new blocks and a new first directory go
//! to the end of the file, and only then does the header point at them. No image data or maker
//! note moves.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use crate::capture_time::Endian;
use crate::error::{MetaError, Result};
use crate::tiff::{
    ASCII_TYPE, BYTE_TYPE, ENTRY_BYTES, ENTRY_TYPE_POSITION, ENTRY_VALUE_COUNT_POSITION,
    ENTRY_VALUE_POSITION, Entry, FIRST_IFD_OFFSET_POSITION, FirstDirectory, HEADER_BYTES,
    HeldBlocks, INLINE_VALUE_BYTES, IPTC_TAG, LARGEST_BLOCK_BYTES, ORIENTATION_TAG, PHOTOSHOP_TAG,
    Repeats, SHORT_TYPE, UNDEFINED_TYPE, XMP_TAG, blocks_in, read_directory, read_exactly_at,
    read_header, tag_of, type_bytes, value_range, writable_first_directory,
};
use crate::tiff_complete::{PointedAt, what_a_whole_file_points_at};

/// What an edit puts in place of what the file holds; `None` keeps what is there.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct NewBlocks {
    pub(crate) xmp_packet: Option<Vec<u8>>,
    pub(crate) iim_block: Option<Vec<u8>>,
    pub(crate) orientation: Option<u16>,
    /// New values for tags that say the same again; `None` drops the tag.
    pub(crate) repeats: Repeats,
}

/// An EXIF block, which is a TIFF of its own, with the orientation and repeating tags `new` states;
/// `None` when that changes nothing in it.
pub(crate) fn rewritten_exif(exif: &[u8], new: &NewBlocks) -> Result<Option<Vec<u8>>> {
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

pub(crate) trait Storage: Read + Write + Seek {
    fn sync(&mut self) -> io::Result<()>;
    fn truncate(&mut self, length: u64) -> io::Result<()>;
}

impl Storage for File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }

    fn truncate(&mut self, length: u64) -> io::Result<()> {
        self.set_len(length)
    }
}

impl Storage for Cursor<Vec<u8>> {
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
    expected: HeldBlocks,
    replaced: Vec<Range<u64>>,
}

pub(crate) fn rewrite_tiff_file(
    path: &Path,
    compose: impl FnOnce(&mut File, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<()> {
    // Two writers appending at once would overwrite each other's blocks.
    static ONE_REWRITE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_REWRITE_AT_A_TIME
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let mut tiff = File::open(path)?;
    let stamp_when_read = stamp_of(&tiff.metadata()?);
    let Some(rewrite) = plan_rewrite(&mut tiff, compose)? else {
        return Ok(());
    };
    let mut writable = open_for_rewriting(path)?;
    if stamp_of(&writable.metadata()?) != stamp_when_read {
        return Err(MetaError::FileChanged);
    }
    apply_rewrite(&mut writable, &rewrite)
}

/// A rewritten copy of a TIFF held in memory, or `None` when the edit changes nothing in it.
pub(crate) fn rewritten_tiff(
    tiff: &[u8],
    compose: impl FnOnce(&mut Cursor<Vec<u8>>, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<Option<Vec<u8>>> {
    let mut copy = Cursor::new(tiff.to_vec());
    let Some(rewrite) = plan_rewrite(&mut copy, compose)? else {
        return Ok(None);
    };
    apply_rewrite(&mut copy, &rewrite)?;
    Ok(Some(copy.into_inner()))
}

/// What tells a file from the one it was: its length and when it was written.
pub(crate) fn stamp_of(metadata: &fs::Metadata) -> (u64, Option<SystemTime>) {
    (metadata.len(), metadata.modified().ok())
}

pub(crate) fn open_for_rewriting(path: &Path) -> Result<File> {
    if fs::metadata(path)?.permissions().readonly() {
        return Err(MetaError::ReadOnly);
    }
    Ok(OpenOptions::new().read(true).write(true).open(path)?)
}

pub(crate) fn plan_rewrite<Tiff: Read + Seek>(
    tiff: &mut Tiff,
    compose: impl FnOnce(&mut Tiff, &HeldBlocks) -> Result<NewBlocks>,
) -> Result<Option<Rewrite>> {
    let old_length = tiff.seek(SeekFrom::End(0))?;
    let directory = writable_first_directory(tiff)?;
    let pointed_at = what_a_whole_file_points_at(tiff, &directory, old_length)?;
    refuse_a_page_chain_back_to_the_first_directory(&pointed_at)?;
    refuse_a_tag_listed_twice(&directory, [XMP_TAG, IPTC_TAG, ORIENTATION_TAG])?;
    let existing = blocks_in(tiff, &directory)?;
    refuse_blocks_out_of_reach(&directory, &existing)?;
    let new = compose(tiff, &existing)?;
    if new == NewBlocks::default() {
        return Ok(None);
    }
    refuse_a_tag_listed_twice(&directory, new.repeats.keys().copied())?;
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

// why: the old first directory stays where it is, so a chain that names it would show it as a page
// beside the new one
fn refuse_a_page_chain_back_to_the_first_directory(pointed_at: &PointedAt) -> Result<()> {
    match pointed_at.names_the_first_directory {
        true => Err(MetaError::TiffDirectoryDamaged),
        false => Ok(()),
    }
}

fn refuse_a_tag_listed_twice(
    directory: &FirstDirectory,
    tags_we_change: impl IntoIterator<Item = u16>,
) -> Result<()> {
    let lists_one_twice = tags_we_change.into_iter().any(|tag| {
        directory
            .entries
            .iter()
            .filter(|entry| tag_of(directory.byte_order, entry) == Some(tag))
            .count()
            > 1
    });
    match lists_one_twice {
        true => Err(MetaError::TiffDirectoryDamaged),
        false => Ok(()),
    }
}

fn refuse_blocks_out_of_reach(directory: &FirstDirectory, existing: &HeldBlocks) -> Result<()> {
    if directory.entry(XMP_TAG).is_some() && existing.xmp_packet.is_none() {
        return Err(MetaError::BlockUnreadable { block: "XMP" });
    }
    if directory.entry(IPTC_TAG).is_some() && existing.iim_block.is_none() {
        return Err(MetaError::BlockUnreadable { block: "IPTC" });
    }
    Ok(())
}

fn refuse_blocks_too_large_to_read_back(new: &NewBlocks) -> Result<()> {
    let too_large = [&new.xmp_packet, &new.iim_block]
        .into_iter()
        .chain(new.repeats.values())
        .flatten()
        .any(|block| block.len() as u64 > LARGEST_BLOCK_BYTES);
    match too_large {
        true => Err(MetaError::TooLargeForTiff),
        false => Ok(()),
    }
}

fn blocks_after(mut blocks: HeldBlocks, new: NewBlocks) -> HeldBlocks {
    blocks.xmp_packet = new.xmp_packet.or(blocks.xmp_packet);
    blocks.iim_block = new.iim_block.map(padded_to_longs).or(blocks.iim_block);
    blocks.orientation = new.orientation.or(blocks.orientation);
    for (tag, value) in new.repeats {
        match value {
            Some(value) => blocks.repeats.insert(tag, Some(value)),
            None => blocks.repeats.remove(&tag),
        };
    }
    blocks
}

// The header pointer is rewritten and the replaced values are zeroed.
fn refuse_to_overwrite_image_data(pointed_at: &PointedAt, replaced: &[Range<u64>]) -> Result<()> {
    let header = 0..HEADER_BYTES;
    let overwrites_image_data = pointed_at.image_data.iter().any(|image_data| {
        overlap(image_data, &header) || replaced.iter().any(|range| overlap(image_data, range))
    });
    match overwrites_image_data {
        true => Err(MetaError::TiffDirectoryDamaged),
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
    let replaced_tags: Vec<u16> = [
        (XMP_TAG, new.xmp_packet.is_some()),
        (IPTC_TAG, new.iim_block.is_some()),
    ]
    .into_iter()
    .filter_map(|(tag, is_replaced)| is_replaced.then_some(tag))
    .chain(new.repeats.keys().copied())
    .collect();
    let stays = |entry: &&Entry| {
        !tag_of(directory.byte_order, entry).is_some_and(|tag| replaced_tags.contains(&tag))
    };
    replaced_tags
        .iter()
        .filter_map(|&tag| {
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
                    .filter(stays)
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
        let entry = entry_of(&mut entries, byte_order, XMP_TAG, BYTE_TYPE);
        point_entry_at(entry, byte_order, packet.len(), offset)?;
    }
    if let Some(block) = &new.iim_block {
        let block = padded_to_longs(block.clone());
        let offset = append_on_an_even_offset(&mut appended, old_length, &block);
        let entry = entry_of(&mut entries, byte_order, IPTC_TAG, UNDEFINED_TYPE);
        point_entry_at(entry, byte_order, block.len(), offset)?;
    }
    if let Some(orientation) = new.orientation {
        let entry = entry_of(&mut entries, byte_order, ORIENTATION_TAG, SHORT_TYPE);
        set_type(entry, byte_order, SHORT_TYPE);
        set_inline_value(entry, byte_order, &byte_order.u16_bytes(orientation))?;
    }
    for (&tag, value) in &new.repeats {
        let Some(value) = value else {
            entries.retain(|entry| tag_of(byte_order, entry) != Some(tag));
            continue;
        };
        let entry = entry_of(&mut entries, byte_order, tag, ASCII_TYPE);
        // why: Photoshop's resources keep the type they have; the others are text whatever an
        // earlier writer called them
        if tag != PHOTOSHOP_TAG {
            set_type(entry, byte_order, ASCII_TYPE);
        }
        match value.len() as u64 > INLINE_VALUE_BYTES {
            true => {
                let offset = append_on_an_even_offset(&mut appended, old_length, value);
                point_entry_at(entry, byte_order, value.len(), offset)?;
            }
            false => set_inline_value(entry, byte_order, value)?,
        }
    }

    let directory_offset = append_on_an_even_offset(&mut appended, old_length, &[]);
    let count = u16::try_from(entries.len()).map_err(|_| MetaError::TiffDirectoryDamaged)?;
    appended.extend(byte_order.u16_bytes(count));
    appended.extend(entries.as_flattened());
    appended.extend(directory.next_offset);

    let new_length = old_length + appended.len() as u64;
    u32::try_from(new_length).map_err(|_| MetaError::TooLargeForTiff)?;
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

// The entry of `tag`, which is added with `type_if_new` when the directory has none: in tag order,
// as TIFF 6.0 asks, without moving the entries already there.
fn entry_of(
    entries: &mut Vec<Entry>,
    byte_order: Endian,
    tag: u16,
    type_if_new: u16,
) -> &mut Entry {
    let position = entries
        .iter()
        .position(|entry| tag_of(byte_order, entry) == Some(tag));
    let position = position.unwrap_or_else(|| {
        let mut entry = [0; ENTRY_BYTES];
        entry[..ENTRY_TYPE_POSITION].copy_from_slice(&byte_order.u16_bytes(tag));
        set_type(&mut entry, byte_order, type_if_new);
        let in_order = entries
            .iter()
            .position(|other| tag_of(byte_order, other) > Some(tag))
            .unwrap_or(entries.len());
        entries.insert(in_order, entry);
        in_order
    });
    &mut entries[position]
}

fn set_type(entry: &mut Entry, byte_order: Endian, type_code: u16) {
    entry[ENTRY_TYPE_POSITION..ENTRY_VALUE_COUNT_POSITION]
        .copy_from_slice(&byte_order.u16_bytes(type_code));
}

fn set_value_count(entry: &mut Entry, byte_order: Endian, length: usize) -> Result<()> {
    let type_code = [entry[ENTRY_TYPE_POSITION], entry[ENTRY_TYPE_POSITION + 1]];
    let bytes_each = type_bytes(byte_order.u16_from(type_code)).unwrap_or(1);
    if !(length as u64).is_multiple_of(bytes_each) {
        return Err(MetaError::TiffDirectoryDamaged);
    }
    let count =
        u32::try_from(length as u64 / bytes_each).map_err(|_| MetaError::TooLargeForTiff)?;
    entry[ENTRY_VALUE_COUNT_POSITION..ENTRY_VALUE_POSITION]
        .copy_from_slice(&byte_order.u32_bytes(count));
    Ok(())
}

fn point_entry_at(entry: &mut Entry, byte_order: Endian, length: usize, offset: u64) -> Result<()> {
    debug_assert!(
        length as u64 > INLINE_VALUE_BYTES,
        "a shorter value sits in the entry"
    );
    set_value_count(entry, byte_order, length)?;
    let offset = u32::try_from(offset).map_err(|_| MetaError::TooLargeForTiff)?;
    entry[ENTRY_VALUE_POSITION..].copy_from_slice(&byte_order.u32_bytes(offset));
    Ok(())
}

fn set_inline_value(entry: &mut Entry, byte_order: Endian, value: &[u8]) -> Result<()> {
    debug_assert!(value.len() as u64 <= INLINE_VALUE_BYTES);
    set_value_count(entry, byte_order, value.len())?;
    let field = &mut entry[ENTRY_VALUE_POSITION..];
    field.fill(0);
    field[..value.len()].copy_from_slice(value);
    Ok(())
}

/// Until the header is rewritten the old metadata is in force, so any failure before that leaves
/// the file as it was.
pub(crate) fn apply_rewrite(tiff: &mut impl Storage, rewrite: &Rewrite) -> Result<()> {
    if tiff.seek(SeekFrom::End(0))? != rewrite.old_length
        || directory_offset_in(tiff)? != Some(rewrite.old_directory_offset)
    {
        return Err(MetaError::FileChanged);
    }
    if let Err(failure) = append_and_check(tiff, rewrite) {
        cut_off_what_was_appended(tiff, rewrite);
        return Err(failure);
    }
    if let Err(failure) = point_header_at(tiff, rewrite, u64::from(rewrite.new_directory_offset)) {
        put_back_a_half_written_header(tiff, rewrite);
        cut_off_what_was_appended(tiff, rewrite);
        return Err(failure);
    }
    // The save is done; what is left behind here is only dead bytes.
    let _ = zero_the_replaced_values(tiff, rewrite);
    Ok(())
}

fn append_and_check(tiff: &mut impl Storage, rewrite: &Rewrite) -> Result<()> {
    tiff.seek(SeekFrom::Start(rewrite.old_length))?;
    tiff.write_all(&rewrite.appended)?;
    tiff.sync()?;
    check_that_it_reads_back(tiff, rewrite)
}

fn check_that_it_reads_back(tiff: &mut impl Storage, rewrite: &Rewrite) -> Result<()> {
    let appended_length = rewrite.appended.len() as u64;
    let has_the_planned_length =
        tiff.seek(SeekFrom::End(0))? == rewrite.old_length + appended_length;
    let tail = read_exactly_at(tiff, rewrite.old_length, appended_length)?;
    let new_offset = u64::from(rewrite.new_directory_offset);
    let blocks = match read_directory(tiff, rewrite.byte_order, new_offset)? {
        Some(directory) => Some(blocks_in(tiff, &directory)?),
        None => None,
    };
    let is_as_meant = has_the_planned_length
        && tail.as_deref() == Some(rewrite.appended.as_slice())
        && blocks.as_ref() == Some(&rewrite.expected);
    match is_as_meant {
        true => Ok(()),
        false => Err(MetaError::WriteUnverified),
    }
}

fn point_header_at(tiff: &mut impl Storage, rewrite: &Rewrite, offset: u64) -> Result<()> {
    let offset = u32::try_from(offset).map_err(|_| MetaError::TooLargeForTiff)?;
    tiff.seek(SeekFrom::Start(FIRST_IFD_OFFSET_POSITION as u64))?;
    tiff.write_all(&rewrite.byte_order.u32_bytes(offset))?;
    Ok(tiff.sync()?)
}

fn directory_offset_in(tiff: &mut impl Storage) -> io::Result<Option<u64>> {
    Ok(read_header(tiff)?.map(|header| header.first_ifd_offset))
}

fn put_back_a_half_written_header(tiff: &mut impl Storage, rewrite: &Rewrite) {
    let new_offset = u64::from(rewrite.new_directory_offset);
    let is_neither = directory_offset_in(tiff).is_ok_and(|offset| {
        offset.is_some_and(|offset| offset != rewrite.old_directory_offset && offset != new_offset)
    });
    if is_neither {
        let _ = point_header_at(tiff, rewrite, rewrite.old_directory_offset);
    }
}

// Cuts only when the header still points at the old directory and everything past the old end
// is what this rewrite wrote.
fn cut_off_what_was_appended(tiff: &mut impl Storage, rewrite: &Rewrite) {
    let header_is_old =
        directory_offset_in(tiff).is_ok_and(|offset| offset == Some(rewrite.old_directory_offset));
    let Ok(length) = tiff.seek(SeekFrom::End(0)) else {
        return;
    };
    let Some(added) = length
        .checked_sub(rewrite.old_length)
        .filter(|&added| added > 0 && added <= rewrite.appended.len() as u64)
    else {
        return;
    };
    let tail = read_exactly_at(tiff, rewrite.old_length, added);
    let is_ours = tail.is_ok_and(|tail| tail.as_deref() == rewrite.appended.get(..added as usize));
    if header_is_old && is_ours && tiff.truncate(rewrite.old_length).is_ok() {
        let _ = tiff.sync();
    }
}

// why: a name or caption the edit removed must not travel on inside a delivered file
fn zero_the_replaced_values(tiff: &mut impl Storage, rewrite: &Rewrite) -> io::Result<()> {
    for range in &rewrite.replaced {
        tiff.seek(SeekFrom::Start(range.start))?;
        io::copy(&mut io::repeat(0).take(range.end - range.start), tiff)?;
    }
    tiff.sync()
}

#[cfg(test)]
#[path = "tiff_rewrite_tests.rs"]
pub(crate) mod tests;
