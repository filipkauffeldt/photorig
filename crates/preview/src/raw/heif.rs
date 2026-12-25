use std::ops::Range;

use photorig_core::Orientation;

use super::iso_boxes::{IsoBox, find, read_children, require};
use super::previews::jpeg_preview_spanning;
use super::{HevcPicture, Preview, PreviewKind, RawInfo, parse_tiff};
use crate::tiff::{Source, Tiff, none_if_damaged};
use crate::{Error, Result};

// ISO/IEC 14496-12, 4.3: the file type box comes first and names the brands, the major one, a
// version and then the compatible ones.
const FILE_TYPE_BOX: &[u8; 4] = b"ftyp";
const FILE_TYPE_KIND_POSITION: u64 = 4;
const COMPATIBLE_BRANDS_POSITION: usize = 16;
const MAJOR_BRAND: Range<usize> = 8..12;
const MOST_FILE_TYPE_BYTES: u64 = 256;
// ISO/IEC 23008-12, 10 and annex B: the brands of still pictures coded with HEVC, and of image
// files in general.
const HEIF_BRANDS: [&[u8]; 8] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1",
];

// ISO/IEC 14496-12, 8.11: the boxes that describe a file's items and their properties.
const META_BOX: &str = "meta";
const ITEM_INFO_BOX: &str = "iinf";
const ITEM_LOCATION_BOX: &str = "iloc";
const ITEM_DATA_BOX: &str = "idat";
const PRIMARY_ITEM_BOX: &str = "pitm";
const ITEM_PROPERTIES_BOX: &str = "iprp";
const PROPERTY_CONTAINER_BOX: &str = "ipco";
const PROPERTY_ASSOCIATION_BOX: &str = "ipma";
const ROTATION_PROPERTY: &str = "irot";
const SIZE_PROPERTY: &str = "ispe";
const FULL_BOX_HEADER_BYTES: u64 = 4;
// The tables of a camera's file are a few kilobytes, also where it holds hundreds of tiles.
const MOST_TABLE_BYTES: u64 = 1024 * 1024;
// An entry holds numbers, a type and two short names.
const MOST_ITEM_ENTRY_BYTES: u64 = 256;
const XMP_CONTENT_TYPE: &[u8] = b"application/rdf+xml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    Exif,
    Jpeg,
    Xmp,
    Other,
}

#[derive(Debug, Clone, Copy)]
struct Item {
    id: u32,
    kind: ItemKind,
}

#[derive(Debug, Default)]
struct PrimaryProperties {
    orientation: Option<Orientation>,
    size: Option<(u32, u32)>,
}

pub(super) fn is_heif(source: &mut impl Source) -> Result<bool> {
    let mut header = [0; MAJOR_BRAND.end];
    if !source.contains(0, header.len() as u64) {
        return Ok(false);
    }
    source.read_at(0, &mut header)?;
    if &header[FILE_TYPE_KIND_POSITION as usize..MAJOR_BRAND.start] != FILE_TYPE_BOX {
        return Ok(false);
    }
    let [a, b, c, d, ..] = header;
    let length = u64::from(u32::from_be_bytes([a, b, c, d]))
        .min(MOST_FILE_TYPE_BYTES)
        .min(source.byte_length());
    let mut file_type = vec![0; (length as usize).max(header.len())];
    source.read_at(0, &mut file_type)?;
    let compatible = file_type
        .get(COMPATIBLE_BRANDS_POSITION..)
        .unwrap_or_default()
        .as_chunks::<4>()
        .0;
    Ok(std::iter::once(&file_type[MAJOR_BRAND])
        .chain(compatible.iter().map(|brand| &brand[..]))
        .any(|brand| HEIF_BRANDS.contains(&brand)))
}

pub(super) fn read_heif(source: &mut impl Source) -> Result<RawInfo> {
    let meta = read_meta(source)?;
    let items = read_items(source, &meta)?;
    let exif = none_if_damaged(read_exif_item(source, &meta, &items))?
        .flatten()
        .unwrap_or_default();
    let properties = none_if_damaged(read_primary_properties(source, &meta))?.unwrap_or_default();
    let stamp = match exif.full_jpeg() {
        Some(&thumbnail) => Some(as_stamp(thumbnail)),
        None => none_if_damaged(read_jpeg_item(source, &meta, &items))?.flatten(),
    };
    Ok(RawInfo {
        // The picture's own rotation governs how it is shown; Exif repeats it, or says nothing.
        orientation: properties.orientation.unwrap_or(exif.orientation),
        pixel_size: properties.size.or(exif.pixel_size),
        // why: a HEIF the camera wrote is already cut to what it framed
        framing: None,
        previews: Vec::new(),
        hevc_picture: Some(HevcPicture { stamp }),
        ..exif
    })
}

pub(super) fn locate_xmp_item(source: &mut impl Source) -> Result<Option<Range<u64>>> {
    let meta = read_meta(source)?;
    let items = read_items(source, &meta)?;
    locate_first_of(source, &meta, &items, ItemKind::Xmp)
}

fn read_meta(source: &mut impl Source) -> Result<Vec<IsoBox>> {
    let top_level = read_children(source, 0..source.byte_length())?;
    let meta = require(&top_level, META_BOX)?;
    read_children(
        source,
        meta.body.start + FULL_BOX_HEADER_BYTES..meta.body.end,
    )
}

fn read_items(source: &mut impl Source, meta: &[IsoBox]) -> Result<Vec<Item>> {
    let item_info = require(meta, ITEM_INFO_BOX)?;
    // The entry count after the version is two bytes in version 0 and four after it.
    let count_bytes = match read_up_to(source, item_info.body.clone(), 1)?.first() {
        Some(0) => 2,
        _ => 4,
    };
    let entries_start = item_info.body.start + FULL_BOX_HEADER_BYTES + count_bytes;
    let entries = read_children(source, entries_start..item_info.body.end)?;
    let mut items = Vec::new();
    for entry in entries {
        let bytes = read_up_to(source, entry.body, MOST_ITEM_ENTRY_BYTES)?;
        items.extend(parse_item_entry(&bytes));
    }
    Ok(items)
}

fn parse_item_entry(entry: &[u8]) -> Option<Item> {
    let mut fields = Fields(entry);
    let version = fields.number(1)?;
    fields.take(3)?;
    let id_bytes = match version {
        2 => 2,
        3 => 4,
        _ => return None,
    };
    let id = u32::try_from(fields.number(id_bytes)?).ok()?;
    fields.take(2)?;
    let kind = match fields.take(4)? {
        b"Exif" => ItemKind::Exif,
        b"jpeg" => ItemKind::Jpeg,
        b"mime" if fields.0.split(|&byte| byte == 0).nth(1) == Some(XMP_CONTENT_TYPE) => {
            ItemKind::Xmp
        }
        _ => ItemKind::Other,
    };
    Some(Item { id, kind })
}

fn locate_first_of(
    source: &mut impl Source,
    meta: &[IsoBox],
    items: &[Item],
    kind: ItemKind,
) -> Result<Option<Range<u64>>> {
    let Some(item) = items.iter().find(|item| item.kind == kind) else {
        return Ok(None);
    };
    let locations = require(meta, ITEM_LOCATION_BOX)?;
    let table = read_up_to(source, locations.body.clone(), MOST_TABLE_BYTES)?;
    let Some(location) = find_location(&table, item.id) else {
        return Ok(None);
    };
    let data = match location.is_in_item_data_box {
        true => require(meta, ITEM_DATA_BOX)?.body.clone(),
        false => 0..source.byte_length(),
    };
    let start = data.start.checked_add(location.offset);
    let end = start.and_then(|start| start.checked_add(location.length));
    Ok(start
        .zip(end)
        .filter(|&(_, end)| end <= data.end)
        .map(|(start, end)| start..end))
}

struct Location {
    is_in_item_data_box: bool,
    offset: u64,
    length: u64,
}

// ISO/IEC 14496-12, 8.11.3. Only an item in one piece is located: cameras write no other.
fn find_location(table: &[u8], wanted: u32) -> Option<Location> {
    let mut fields = Fields(table);
    let version = fields.number(1)?;
    fields.take(3)?;
    let sizes = fields.number(1)?;
    let (offset_bytes, length_bytes) = ((sizes >> 4) as usize, (sizes & 0xf) as usize);
    let sizes = fields.number(1)?;
    let base_offset_bytes = (sizes >> 4) as usize;
    let index_bytes = match version {
        1 | 2 => (sizes & 0xf) as usize,
        _ => 0,
    };
    let id_bytes = match version {
        2 => 4,
        _ => 2,
    };
    // Also keeps the walk over an item's pieces moving through the table.
    if length_bytes == 0 {
        return None;
    }
    let item_count = fields.number(id_bytes)?;
    for _ in 0..item_count {
        let id = fields.number(id_bytes)?;
        let construction_method = match version {
            1 | 2 => fields.number(2)? & 0xf,
            _ => 0,
        };
        fields.take(2)?;
        let base_offset = fields.number(base_offset_bytes)?;
        let piece_count = fields.number(2)?;
        let mut piece = (0, 0);
        for _ in 0..piece_count {
            fields.take(index_bytes)?;
            piece = (fields.number(offset_bytes)?, fields.number(length_bytes)?);
        }
        if id == u64::from(wanted) {
            let (offset, length) = piece;
            return (piece_count == 1 && construction_method <= 1).then_some(Location {
                is_in_item_data_box: construction_method == 1,
                offset: base_offset.checked_add(offset)?,
                length,
            });
        }
    }
    None
}

// ISO/IEC 23008-12, annex A: the item starts with how far into the rest the TIFF header is.
fn read_exif_item(
    source: &mut impl Source,
    meta: &[IsoBox],
    items: &[Item],
) -> Result<Option<RawInfo>> {
    let Some(item) = locate_first_of(source, meta, items, ItemKind::Exif)? else {
        return Ok(None);
    };
    let mut header_offset = [0; 4];
    source.read_at(item.start, &mut header_offset)?;
    let header_position = (item.start + 4)
        .checked_add(u64::from(u32::from_be_bytes(header_offset)))
        .filter(|&position| position < item.end)
        .ok_or(Error::Corrupt("the Exif header lies outside its item"))?;
    let header = Tiff::open(source, header_position)?;
    parse_tiff(source, header).map(Some)
}

fn read_jpeg_item(
    source: &mut impl Source,
    meta: &[IsoBox],
    items: &[Item],
) -> Result<Option<Preview>> {
    let Some(item) = locate_first_of(source, meta, items, ItemKind::Jpeg)? else {
        return Ok(None);
    };
    let length = item.end - item.start;
    let preview = jpeg_preview_spanning(source, PreviewKind::LetterboxedStamp, item.start, length)?;
    Ok(preview)
}

fn as_stamp(thumbnail: Preview) -> Preview {
    Preview {
        kind: PreviewKind::LetterboxedStamp,
        ..thumbnail
    }
}

fn read_primary_properties(source: &mut impl Source, meta: &[IsoBox]) -> Result<PrimaryProperties> {
    let primary = require(meta, PRIMARY_ITEM_BOX)?;
    let primary = read_up_to(source, primary.body.clone(), MOST_ITEM_ENTRY_BYTES)?;
    let properties_box = require(meta, ITEM_PROPERTIES_BOX)?;
    let children = read_children(source, properties_box.body.clone())?;
    let container = require(&children, PROPERTY_CONTAINER_BOX)?;
    let properties = read_children(source, container.body.clone())?;
    let associations = require(&children, PROPERTY_ASSOCIATION_BOX)?;
    let associations = read_up_to(source, associations.body.clone(), MOST_TABLE_BYTES)?;
    let of_primary: Vec<IsoBox> = parse_primary_id(&primary)
        .and_then(|id| property_indices_of(&associations, id))
        .unwrap_or_default()
        .into_iter()
        // Property indices count from one.
        .filter_map(|index| properties.get(usize::from(index).checked_sub(1)?).cloned())
        .collect();

    let mut found = PrimaryProperties::default();
    if let Some(rotation) = find(&of_primary, ROTATION_PROPERTY) {
        let bytes = read_up_to(source, rotation.body.clone(), 1)?;
        found.orientation = bytes.first().map(|&angle| turned_anticlockwise(angle));
    }
    if let Some(size) = find(&of_primary, SIZE_PROPERTY) {
        let width = size.read_u32(source, FULL_BOX_HEADER_BYTES)?;
        let height = size.read_u32(source, FULL_BOX_HEADER_BYTES + 4)?;
        found.size = Some((width, height));
    }
    Ok(found)
}

fn parse_primary_id(primary: &[u8]) -> Option<u32> {
    let mut fields = Fields(primary);
    let id_bytes = match fields.number(1)? {
        0 => 2,
        _ => 4,
    };
    fields.take(3)?;
    u32::try_from(fields.number(id_bytes)?).ok()
}

// ISO/IEC 14496-12, 8.11.14. The top bit of an index says whether the property is essential.
fn property_indices_of(associations: &[u8], wanted: u32) -> Option<Vec<u16>> {
    let mut fields = Fields(associations);
    let version = fields.number(1)?;
    let has_wide_indices = fields.number(3)? & 1 == 1;
    let id_bytes = match version {
        0 => 2,
        _ => 4,
    };
    let item_count = fields.number(4)?;
    for _ in 0..item_count {
        let id = fields.number(id_bytes)?;
        let index_count = fields.number(1)?;
        let mut indices = Vec::new();
        for _ in 0..index_count {
            let index = match has_wide_indices {
                true => fields.number(2)? & 0x7fff,
                false => fields.number(1)? & 0x7f,
            };
            indices.push(index as u16);
        }
        if id == u64::from(wanted) {
            return Some(indices);
        }
    }
    None
}

// ISO/IEC 23008-12, 6.5.10: quarter turns anticlockwise. Exif numbers these 1, 8, 3 and 6.
fn turned_anticlockwise(angle: u8) -> Orientation {
    Orientation::from_exif([1, 8, 3, 6][usize::from(angle & 3)])
}

fn read_up_to(source: &mut impl Source, body: Range<u64>, most_bytes: u64) -> Result<Vec<u8>> {
    let length = body.end.saturating_sub(body.start).min(most_bytes);
    let mut bytes = vec![0; length as usize];
    source.read_at(body.start, &mut bytes)?;
    Ok(bytes)
}

// The numbers of a table, read front to back.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self, length: usize) -> Option<u64> {
        if length > size_of::<u64>() {
            return None;
        }
        let bytes = self.take(length)?;
        Some(
            bytes
                .iter()
                .fold(0, |number, &byte| number << 8 | u64::from(byte)),
        )
    }
}
