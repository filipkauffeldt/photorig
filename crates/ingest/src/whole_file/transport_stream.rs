//! An MPEG transport stream is equal packets and states no end.

use std::io::{self, Read, Seek, SeekFrom};

use super::{Completeness, read_array};

// ISO/IEC 13818-1 §2.4.3.2.
const SYNC_BYTE: u8 = 0x47;

#[derive(Clone, Copy)]
struct Packets {
    bytes: u64,
    sync_at: u64,
}

// ISO/IEC 13818-1 packets, and the Blu-ray and AVCHD ones that put a 4-byte time stamp first.
const PACKET_LAYOUTS: [Packets; 2] = [
    Packets {
        bytes: 188,
        sync_at: 0,
    },
    Packets {
        bytes: 192,
        sync_at: 4,
    },
];

pub(super) fn completeness(file: &mut (impl Read + Seek), length: u64) -> io::Result<Completeness> {
    let Some(packets) = recognise_packets(file, length)? else {
        return Ok(Completeness::Unproven);
    };
    let ends_with_a_whole_packet = length.is_multiple_of(packets.bytes)
        && has_sync_byte(file, length - packets.bytes + packets.sync_at)?;
    Ok(match ends_with_a_whole_packet {
        true => Completeness::Unproven,
        false => Completeness::CutShort,
    })
}

// By the first two packets, or the first alone in a file too short for two.
fn recognise_packets(file: &mut (impl Read + Seek), length: u64) -> io::Result<Option<Packets>> {
    for packets in PACKET_LAYOUTS {
        let second_sync_at = packets.bytes + packets.sync_at;
        if packets.sync_at < length
            && has_sync_byte(file, packets.sync_at)?
            && (second_sync_at >= length || has_sync_byte(file, second_sync_at)?)
        {
            return Ok(Some(packets));
        }
    }
    Ok(None)
}

fn has_sync_byte(file: &mut (impl Read + Seek), position: u64) -> io::Result<bool> {
    file.seek(SeekFrom::Start(position))?;
    Ok(read_array(file)? == [SYNC_BYTE])
}
