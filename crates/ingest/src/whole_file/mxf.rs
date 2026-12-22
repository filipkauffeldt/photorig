//! SMPTE ST 377-1: an MXF file is KLV packets. Its header partition pack states where the
//! footer partition starts, and an optional random index pack ends the file.

use std::io::{self, Read, Seek, SeekFrom};

use super::{Completeness, read_array};

// §7.1: the key of every partition pack, up to the byte naming its kind.
const PARTITION_PACK_KEY: [u8; 13] = [
    0x06, 0x0E, 0x2B, 0x34, 0x02, 0x05, 0x01, 0x01, 0x0D, 0x01, 0x02, 0x01, 0x01,
];
const HEADER_PARTITION: u8 = 0x02;
const FOOTER_PARTITION: u8 = 0x04;
// §12.1: the random index pack has this kind among the partition packs' keys.
const RANDOM_INDEX_PACK: u8 = 0x11;
// §6.6: what may precede the header partition pack is shorter than this.
const LONGEST_RUN_IN: u64 = 65_535;
// SMPTE ST 336: every key starts so.
const KEY_PREFIX: [u8; 4] = [0x06, 0x0E, 0x2B, 0x34];
// SMPTE ST 336: a 16-byte key, then the BER length of the value.
const KEY_BYTES: u64 = 16;
// §7.1, table of the partition pack: FooterPartition, HeaderByteCount and IndexByteCount.
const FOOTER_OFFSET_AT: u64 = 24;
// The footer partition holds its metadata and index in a few packets.
const MOST_FOOTER_PACKETS: usize = 10_000;

struct Packet {
    key: [u8; KEY_BYTES as usize],
    value_at: u64,
    end: u64,
}

impl Packet {
    fn is_partition_pack_of(&self, kind: u8) -> bool {
        self.key.starts_with(&PARTITION_PACK_KEY) && self.key[PARTITION_PACK_KEY.len()] == kind
    }
}

struct Footer {
    offset: u64,
    header_bytes: u64,
    index_bytes: u64,
}

pub(super) fn completeness(file: &mut (impl Read + Seek), length: u64) -> io::Result<Completeness> {
    let Some(header_at) = find_header_partition(file)? else {
        return Ok(Completeness::CutShort);
    };
    let Some(header) = read_packet(file, header_at, length)? else {
        return Ok(Completeness::CutShort);
    };
    let Some(footer) = read_footer_fields(file, &header)? else {
        return Ok(Completeness::CutShort);
    };
    if footer.offset == 0 {
        // Never filled in: only an index pack tells that the writer reached the end.
        return Ok(match ends_with_random_index_pack(file, length)? {
            true => Completeness::Whole,
            false => Completeness::Unproven,
        });
    }
    let Some(footer_at) = header_at.checked_add(footer.offset) else {
        return Ok(Completeness::CutShort);
    };
    follow_footer_to_the_end(file, footer_at, length)
}

fn find_header_partition(file: &mut (impl Read + Seek)) -> io::Result<Option<u64>> {
    let mut head = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.take(LONGEST_RUN_IN + KEY_BYTES)
        .read_to_end(&mut head)?;
    let found = head
        .windows(PARTITION_PACK_KEY.len() + 1)
        .position(|bytes| {
            bytes.starts_with(&PARTITION_PACK_KEY)
                && bytes[PARTITION_PACK_KEY.len()] == HEADER_PARTITION
        });
    Ok(found.map(|position| position as u64))
}

/// The packet at `position`, if all of it is in the file.
fn read_packet(
    file: &mut (impl Read + Seek),
    position: u64,
    length: u64,
) -> io::Result<Option<Packet>> {
    if position >= length || length - position <= KEY_BYTES {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(position))?;
    let key: [u8; KEY_BYTES as usize] = read_array(file)?;
    let [first_length_byte] = read_array(file)?;
    let mut value_at = position + KEY_BYTES + 1;
    let mut value_bytes = u64::from(first_length_byte);
    if first_length_byte >= 0x80 {
        let length_bytes = u64::from(first_length_byte & 0x7F);
        if !(1..=8).contains(&length_bytes) || length - value_at < length_bytes {
            return Ok(None);
        }
        value_bytes = 0;
        for _byte in 0..length_bytes {
            let [byte] = read_array(file)?;
            value_bytes = value_bytes << 8 | u64::from(byte);
        }
        value_at += length_bytes;
    }
    let end = value_at
        .checked_add(value_bytes)
        .filter(|&end| end <= length);
    Ok(end
        .filter(|_| key.starts_with(&KEY_PREFIX))
        .map(|end| Packet { key, value_at, end }))
}

fn read_footer_fields(
    file: &mut (impl Read + Seek),
    partition: &Packet,
) -> io::Result<Option<Footer>> {
    if partition.end - partition.value_at < FOOTER_OFFSET_AT + size_of::<[u64; 3]>() as u64 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(partition.value_at + FOOTER_OFFSET_AT))?;
    Ok(Some(Footer {
        offset: u64::from_be_bytes(read_array(file)?),
        header_bytes: u64::from_be_bytes(read_array(file)?),
        index_bytes: u64::from_be_bytes(read_array(file)?),
    }))
}

fn follow_footer_to_the_end(
    file: &mut (impl Read + Seek),
    footer_at: u64,
    length: u64,
) -> io::Result<Completeness> {
    let Some(pack) = read_packet(file, footer_at, length)? else {
        return Ok(Completeness::CutShort);
    };
    if !pack.is_partition_pack_of(FOOTER_PARTITION) {
        return Ok(Completeness::CutShort);
    }
    let Some(footer) = read_footer_fields(file, &pack)? else {
        return Ok(Completeness::CutShort);
    };
    let stated_end = pack
        .end
        .saturating_add(footer.header_bytes)
        .saturating_add(footer.index_bytes);
    if stated_end > length {
        return Ok(Completeness::CutShort);
    }
    let mut position = pack.end;
    for _packet in 0..MOST_FOOTER_PACKETS {
        if position == length {
            return Ok(Completeness::Whole);
        }
        let Some(packet) = read_packet(file, position, length)? else {
            return Ok(Completeness::CutShort);
        };
        position = packet.end;
    }
    Ok(Completeness::Unproven)
}

// §12.2: the pack's last four bytes are its own overall length.
fn ends_with_random_index_pack(file: &mut (impl Read + Seek), length: u64) -> io::Result<bool> {
    let Some(length_at) = length.checked_sub(4) else {
        return Ok(false);
    };
    file.seek(SeekFrom::Start(length_at))?;
    let pack_bytes = u64::from(u32::from_be_bytes(read_array(file)?));
    let Some(pack_at) = length.checked_sub(pack_bytes) else {
        return Ok(false);
    };
    let pack = read_packet(file, pack_at, length)?;
    Ok(pack.is_some_and(|pack| pack.end == length && pack.is_partition_pack_of(RANDOM_INDEX_PACK)))
}
