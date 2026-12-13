use super::{ExifDirectory, tag};
use crate::Result;
use crate::tiff::{ByteOrder, Ifd, Source, Tiff, none_if_damaged};

const LONGEST_HEADER: usize = 16;
const BYTE_ORDER_MARKER_BYTES: usize = 2;
// Nikon Z 6 NEF, Olympus E-M1MarkII ORF, PENTAX K-3 PEF and DC-GH5 RW2 samples.
const NIKON_NOTE_TIFF_OFFSET: u64 = 10;
const OLYMPUS_NOTE_BYTE_ORDER_OFFSET: usize = 8;
const OLYMPUS_NOTE_IFD_OFFSET: u64 = 12;
const PENTAX_NOTE_BYTE_ORDER_OFFSET: usize = 8;
const PENTAX_NOTE_IFD_OFFSET: u64 = 10;
const PANASONIC_NOTE_IFD_OFFSET: u64 = 12;

const OM_SYSTEM_NOTE_BYTE_ORDER_OFFSET: usize = 12;
const OM_SYSTEM_NOTE_IFD_OFFSET: u64 = 16;
const OLYMP_NOTE_IFD_OFFSET: u64 = 8;
const PENTAX_AOC_NOTE_BYTE_ORDER_OFFSET: usize = 4;
const PENTAX_AOC_NOTE_IFD_OFFSET: u64 = 6;

const KNOWN_NOTES: [(&[u8], Vendor, Offsets); 7] = [
    (
        b"Nikon\0",
        Vendor::Nikon,
        Offsets::OwnTiffHeader {
            position: NIKON_NOTE_TIFF_OFFSET,
        },
    ),
    (
        b"OLYMPUS\0",
        Vendor::Olympus,
        Offsets::from_note_start(OLYMPUS_NOTE_BYTE_ORDER_OFFSET, OLYMPUS_NOTE_IFD_OFFSET),
    ),
    (
        b"OM SYSTEM\0\0\0",
        Vendor::Olympus,
        Offsets::from_note_start(OM_SYSTEM_NOTE_BYTE_ORDER_OFFSET, OM_SYSTEM_NOTE_IFD_OFFSET),
    ),
    (
        b"OLYMP\0",
        Vendor::Olympus,
        Offsets::from_outer_tiff(None, OLYMP_NOTE_IFD_OFFSET),
    ),
    (
        b"PENTAX \0",
        Vendor::Pentax,
        Offsets::from_note_start(PENTAX_NOTE_BYTE_ORDER_OFFSET, PENTAX_NOTE_IFD_OFFSET),
    ),
    (
        b"AOC\0",
        Vendor::Pentax,
        Offsets::from_outer_tiff(
            Some(PENTAX_AOC_NOTE_BYTE_ORDER_OFFSET),
            PENTAX_AOC_NOTE_IFD_OFFSET,
        ),
    ),
    (
        b"Panasonic\0\0\0",
        Vendor::Panasonic,
        Offsets::from_outer_tiff(None, PANASONIC_NOTE_IFD_OFFSET),
    ),
];

pub(crate) struct MakerNote {
    pub(crate) tiff: Tiff,
    pub(crate) ifd: Ifd,
}

pub(super) enum VendorNote {
    Nikon(MakerNote),
    Olympus(MakerNote),
    Pentax(MakerNote),
    Panasonic(MakerNote),
}

impl VendorNote {
    pub(super) fn nikon(&self) -> Option<&MakerNote> {
        match self {
            Self::Nikon(note) => Some(note),
            Self::Olympus(_) | Self::Pentax(_) | Self::Panasonic(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Vendor {
    Nikon,
    Olympus,
    Pentax,
    Panasonic,
}

#[derive(Clone, Copy)]
enum Offsets {
    OwnTiffHeader {
        position: u64,
    },
    FromNoteStart {
        byte_order_position: usize,
        ifd_position: u64,
    },
    FromOuterTiff {
        byte_order_position: Option<usize>,
        ifd_position: u64,
    },
}

impl Offsets {
    const fn from_note_start(byte_order_position: usize, ifd_position: u64) -> Self {
        Self::FromNoteStart {
            byte_order_position,
            ifd_position,
        }
    }

    const fn from_outer_tiff(byte_order_position: Option<usize>, ifd_position: u64) -> Self {
        Self::FromOuterTiff {
            byte_order_position,
            ifd_position,
        }
    }
}

struct Layout {
    vendor: Vendor,
    tiff: Tiff,
    ifd_offset: u32,
}

pub(super) fn read_vendor_note(
    source: &mut impl Source,
    exif: Option<&ExifDirectory>,
) -> Result<Option<VendorNote>> {
    let Some(exif) = exif else {
        return Ok(None);
    };
    let Some(entry) = exif.ifd.entry(tag::MAKER_NOTE) else {
        return Ok(None);
    };
    let parsed = none_if_damaged(parse_vendor_note(source, exif.tiff, entry.value_position))?;
    Ok(parsed.flatten())
}

fn parse_vendor_note(
    source: &mut impl Source,
    outer: Tiff,
    note_start: u64,
) -> Result<Option<VendorNote>> {
    let Some(layout) = recognize_layout(source, outer, note_start)? else {
        return Ok(None);
    };
    let note = MakerNote {
        tiff: layout.tiff,
        ifd: layout.tiff.read_ifd(source, layout.ifd_offset)?,
    };
    Ok(Some(match layout.vendor {
        Vendor::Nikon => VendorNote::Nikon(note),
        Vendor::Olympus => VendorNote::Olympus(note),
        Vendor::Pentax => VendorNote::Pentax(note),
        Vendor::Panasonic => VendorNote::Panasonic(note),
    }))
}

fn recognize_layout(
    source: &mut impl Source,
    outer: Tiff,
    note_start: u64,
) -> Result<Option<Layout>> {
    let header = read_note_header(source, note_start)?;
    let Some(&(_, vendor, offsets)) = KNOWN_NOTES
        .iter()
        .find(|(signature, _, _)| header.starts_with(signature))
    else {
        return Ok(None);
    };
    let placement = place_note_ifd(source, offsets, &header, outer, note_start)?;
    Ok(placement.and_then(|(tiff, ifd_offset)| {
        Some(Layout {
            vendor,
            tiff,
            ifd_offset: u32::try_from(ifd_offset).ok()?,
        })
    }))
}

fn place_note_ifd(
    source: &mut impl Source,
    offsets: Offsets,
    header: &[u8; LONGEST_HEADER],
    outer: Tiff,
    note_start: u64,
) -> Result<Option<(Tiff, u64)>> {
    match offsets {
        Offsets::OwnTiffHeader { position } => {
            let own_header = Tiff::open(source, note_start + position)?;
            Ok(Some((
                own_header.tiff,
                u64::from(own_header.first_ifd_offset),
            )))
        }
        Offsets::FromNoteStart {
            byte_order_position,
            ifd_position,
        } => Ok(
            byte_order_at(header, byte_order_position).map(|byte_order| {
                let tiff = Tiff {
                    base: note_start,
                    byte_order,
                };
                (tiff, ifd_position)
            }),
        ),
        Offsets::FromOuterTiff {
            byte_order_position,
            ifd_position,
        } => {
            let byte_order = byte_order_position
                .and_then(|position| byte_order_at(header, position))
                .unwrap_or(outer.byte_order);
            let tiff = Tiff {
                base: outer.base,
                byte_order,
            };
            let ifd_offset = (note_start + ifd_position).checked_sub(outer.base);
            Ok(ifd_offset.map(|ifd_offset| (tiff, ifd_offset)))
        }
    }
}

fn read_note_header(source: &mut impl Source, note_start: u64) -> Result<[u8; LONGEST_HEADER]> {
    let mut header = [0; LONGEST_HEADER];
    let readable_length = source.byte_length().saturating_sub(note_start);
    let header_length = header.len().min(readable_length as usize);
    source.read_at(note_start, &mut header[..header_length])?;
    Ok(header)
}

fn byte_order_at(header: &[u8; LONGEST_HEADER], position: usize) -> Option<ByteOrder> {
    ByteOrder::from_marker(header.get(position..position + BYTE_ORDER_MARKER_BYTES)?)
}
