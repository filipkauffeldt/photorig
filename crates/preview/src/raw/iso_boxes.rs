use std::ops::Range;

use crate::tiff::Source;
use crate::{Error, Result};

const COMPACT_HEADER_LENGTH: u64 = 8;
const LARGE_HEADER_LENGTH: u64 = 16;
const FOURCC_BYTES: usize = 4;
const U32_BYTES: usize = 4;
const U64_BYTES: usize = 8;
const UUID_BYTES: usize = 16;
const UUID_LENGTH: u64 = UUID_BYTES as u64;
const LENGTH_IN_LARGE_HEADER: u32 = 1;
const LENGTH_TO_THE_END: u32 = 0;
const UUID_KIND: &[u8; FOURCC_BYTES] = b"uuid";
// Camera files hold a few dozen boxes at any one level; a file of nothing but empty boxes holds
// millions.
const MOST_BOXES_IN_ONE_PARENT: usize = 1024;

#[derive(Debug, Clone)]
pub(super) struct IsoBox {
    kind: [u8; FOURCC_BYTES],
    pub(super) body: Range<u64>,
    is_cut_short: bool,
}

impl IsoBox {
    fn is(&self, kind: &str) -> bool {
        self.kind == kind.as_bytes()
    }

    pub(super) fn read_u32(&self, source: &mut impl Source, position_in_body: u64) -> Result<u32> {
        let mut bytes = [0; U32_BYTES];
        self.read_within(source, position_in_body, &mut bytes)?;
        Ok(u32::from_be_bytes(bytes))
    }

    pub(super) fn read_u64(&self, source: &mut impl Source, position_in_body: u64) -> Result<u64> {
        let mut bytes = [0; U64_BYTES];
        self.read_within(source, position_in_body, &mut bytes)?;
        Ok(u64::from_be_bytes(bytes))
    }

    pub(super) fn holds(&self, position_in_body: u64, length: u64) -> bool {
        let start = self.body.start.checked_add(position_in_body);
        let end = start.and_then(|start| start.checked_add(length));
        end.is_some_and(|end| end <= self.body.end)
    }

    fn read_within(
        &self,
        source: &mut impl Source,
        position_in_body: u64,
        destination: &mut [u8],
    ) -> Result<()> {
        if !self.holds(position_in_body, destination.len() as u64) {
            return Err(Error::Corrupt("value lies outside its box"));
        }
        source.read_at(self.body.start + position_in_body, destination)
    }
}

pub(super) fn read_children(
    source: &mut impl Source,
    parent_body: Range<u64>,
) -> Result<Vec<IsoBox>> {
    let mut children = Vec::new();
    let mut position = parent_body.start;
    while children.len() < MOST_BOXES_IN_ONE_PARENT && fits_a_header(position, parent_body.end) {
        let child = read_box_at(source, position, parent_body.end)?;
        position = child.body.end;
        let is_cut_short = child.is_cut_short;
        children.push(child);
        if is_cut_short {
            break;
        }
    }
    Ok(children)
}

pub(super) fn find<'a>(boxes: &'a [IsoBox], kind: &str) -> Option<&'a IsoBox> {
    boxes
        .iter()
        .find(|candidate| candidate.is(kind))
        .filter(|found| !found.is_cut_short)
}

pub(super) fn find_each<'a>(
    boxes: &'a [IsoBox],
    kind: &'a str,
) -> impl Iterator<Item = &'a IsoBox> {
    boxes
        .iter()
        .filter(move |candidate| candidate.is(kind) && !candidate.is_cut_short)
}

pub(super) fn require<'a>(boxes: &'a [IsoBox], kind: &'static str) -> Result<&'a IsoBox> {
    let Some(found) = boxes.iter().find(|candidate| candidate.is(kind)) else {
        return Err(Error::MissingBox(kind));
    };
    match found.is_cut_short {
        true => Err(Error::TruncatedBox(kind)),
        false => Ok(found),
    }
}

pub(super) fn find_uuid(
    source: &mut impl Source,
    boxes: &[IsoBox],
    uuid: [u8; UUID_BYTES],
) -> Result<Option<IsoBox>> {
    for candidate in boxes
        .iter()
        .filter(|candidate| candidate.kind == *UUID_KIND)
    {
        if read_uuid(source, candidate)? == Some(uuid) {
            return Ok(Some(without_uuid(candidate)));
        }
    }
    Ok(None)
}

pub(super) fn require_uuid(
    source: &mut impl Source,
    boxes: &[IsoBox],
    uuid: [u8; UUID_BYTES],
    name: &'static str,
) -> Result<IsoBox> {
    let Some(found) = find_uuid(source, boxes, uuid)? else {
        return Err(Error::MissingBox(name));
    };
    match found.is_cut_short {
        true => Err(Error::TruncatedBox(name)),
        false => Ok(found),
    }
}

fn fits_a_header(position: u64, parent_end: u64) -> bool {
    position
        .checked_add(COMPACT_HEADER_LENGTH)
        .is_some_and(|header_end| header_end <= parent_end)
}

fn read_box_at(source: &mut impl Source, start: u64, parent_end: u64) -> Result<IsoBox> {
    let mut header = [0; COMPACT_HEADER_LENGTH as usize];
    source.read_at(start, &mut header)?;
    let (length_bytes, kind_bytes) = header.split_at(FOURCC_BYTES);
    let stated_length = u32::from_be_bytes(length_bytes.try_into().expect("four length bytes"));
    let kind = kind_bytes.try_into().expect("four kind bytes");
    let (header_length, box_length) = match stated_length {
        LENGTH_IN_LARGE_HEADER => (LARGE_HEADER_LENGTH, read_large_length(source, start)?),
        LENGTH_TO_THE_END => (COMPACT_HEADER_LENGTH, parent_end - start),
        compact => (COMPACT_HEADER_LENGTH, u64::from(compact)),
    };
    if box_length < header_length {
        return Err(Error::Corrupt("box is shorter than its header"));
    }
    let box_end = start.saturating_add(box_length);
    Ok(IsoBox {
        kind,
        body: (start + header_length).min(parent_end)..box_end.min(parent_end),
        is_cut_short: box_end > parent_end,
    })
}

fn read_large_length(source: &mut impl Source, start: u64) -> Result<u64> {
    let mut length = [0; U64_BYTES];
    match source.read_at(start + COMPACT_HEADER_LENGTH, &mut length) {
        Ok(()) => Ok(u64::from_be_bytes(length)),
        Err(Error::Io(failure)) => Err(Error::Io(failure)),
        Err(_) => Ok(u64::MAX),
    }
}

fn read_uuid(source: &mut impl Source, uuid_box: &IsoBox) -> Result<Option<[u8; UUID_BYTES]>> {
    if !uuid_box.holds(0, UUID_LENGTH) {
        return Ok(None);
    }
    let mut uuid = [0; UUID_BYTES];
    source.read_at(uuid_box.body.start, &mut uuid)?;
    Ok(Some(uuid))
}

fn without_uuid(uuid_box: &IsoBox) -> IsoBox {
    IsoBox {
        body: uuid_box.body.start + UUID_LENGTH..uuid_box.body.end,
        ..uuid_box.clone()
    }
}
