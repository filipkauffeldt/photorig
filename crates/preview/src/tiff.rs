use std::io::{Read, Seek, SeekFrom};

use crate::{Error, Result};

const PAGE_LENGTH: u64 = 16 * 1024;
const MAX_IFD_ENTRIES: u16 = 1024;
const MAX_NUMERIC_VALUES: u32 = 64;
const MAX_TEXT_LENGTH: u64 = 256;
// TIFF 6.0 field types; type 13 (IFD) is per TIFF Tech Note 1.
const BYTE: u16 = 1;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;
const UNDEFINED: u16 = 7;
const SIGNED_SHORT: u16 = 8;
const SIGNED_LONG: u16 = 9;
const SIGNED_RATIONAL: u16 = 10;
const FLOAT: u16 = 11;
const DOUBLE: u16 = 12;
const IFD: u16 = 13;
const U16_BYTES: usize = 2;
const U32_BYTES: usize = 4;
const U64_BYTES: usize = 8;
// TIFF 6.0 §2 magic 42; Olympus E-M1MarkII ORF and DC-GH5 RW2 samples carry their own.
const TIFF_MAGIC: u16 = 42;
const OLYMPUS_ORF_MAGIC: u16 = 0x4F52;
const PANASONIC_RW2_MAGIC: u16 = 0x0055;

const OLYMPUS_ORF_SPORT_MAGIC: u16 = 0x5352;
// TIFF 6.0 §2: header fields, IFD entry count, 12-byte entries and next-IFD offset.
const TIFF_HEADER_BYTES: usize = 8;
const BYTE_ORDER_MARKER_BYTES: usize = 2;
const TIFF_MAGIC_POSITION: usize = 2;
const FIRST_IFD_OFFSET_POSITION: usize = 4;
const ENTRY_COUNT_BYTES: usize = 2;
const ENTRY_LENGTH: usize = 12;
const ENTRY_TAG_OFFSET: usize = 0;
const ENTRY_TYPE_OFFSET: usize = 2;
const ENTRY_COUNT_OFFSET: usize = 4;
const ENTRY_VALUE_OFFSET: usize = 8;
const INLINE_VALUE_LENGTH: u64 = 4;
const OFFSET_PAST_END: Error = Error::Corrupt("offset past the end of the file");

pub(crate) trait Source {
    fn byte_length(&self) -> u64;
    fn read_at(&mut self, offset: u64, destination: &mut [u8]) -> Result<()>;

    fn contains(&self, offset: u64, length: u64) -> bool {
        offset
            .checked_add(length)
            .is_some_and(|end| end <= self.byte_length())
    }
}

pub(crate) struct SliceSource<'a>(pub(crate) &'a [u8]);

impl Source for SliceSource<'_> {
    fn byte_length(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, offset: u64, destination: &mut [u8]) -> Result<()> {
        if !self.contains(offset, destination.len() as u64) {
            return Err(OFFSET_PAST_END);
        }
        let start = offset as usize;
        destination.copy_from_slice(&self.0[start..start + destination.len()]);
        Ok(())
    }
}

pub(crate) struct PagedSource<'a, R> {
    reader: &'a mut R,
    byte_length: u64,
    loaded_pages: Vec<(u64, Vec<u8>)>,
}

impl<'a, R: Read + Seek> PagedSource<'a, R> {
    pub(crate) fn new(reader: &'a mut R) -> Result<Self> {
        let byte_length = reader.seek(SeekFrom::End(0))?;
        Ok(Self {
            reader,
            byte_length,
            loaded_pages: Vec::new(),
        })
    }

    fn page(&mut self, page_number: u64) -> Result<&[u8]> {
        let cached_position = self
            .loaded_pages
            .iter()
            .position(|(loaded_number, _)| *loaded_number == page_number);
        let position = match cached_position {
            Some(position) => position,
            None => self.load_page(page_number)?,
        };
        Ok(&self.loaded_pages[position].1)
    }

    fn load_page(&mut self, page_number: u64) -> Result<usize> {
        let page_start = page_number * PAGE_LENGTH;
        debug_assert!(
            page_start < self.byte_length,
            "pages load only inside the file"
        );
        let mut page_bytes = vec![0; PAGE_LENGTH.min(self.byte_length - page_start) as usize];
        self.reader.seek(SeekFrom::Start(page_start))?;
        self.reader.read_exact(&mut page_bytes)?;
        self.loaded_pages.push((page_number, page_bytes));
        Ok(self.loaded_pages.len() - 1)
    }
}

impl<R: Read + Seek> Source for PagedSource<'_, R> {
    fn byte_length(&self) -> u64 {
        self.byte_length
    }

    fn read_at(&mut self, offset: u64, destination: &mut [u8]) -> Result<()> {
        if !self.contains(offset, destination.len() as u64) {
            return Err(OFFSET_PAST_END);
        }
        let mut copied = 0;
        while copied < destination.len() {
            let position = offset + copied as u64;
            let page_bytes = self.page(position / PAGE_LENGTH)?;
            let start_in_page = (position % PAGE_LENGTH) as usize;
            let chunk_length = (page_bytes.len() - start_in_page).min(destination.len() - copied);
            destination[copied..copied + chunk_length]
                .copy_from_slice(&page_bytes[start_in_page..start_in_page + chunk_length]);
            copied += chunk_length;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteOrder {
    Little,
    Big,
}

impl ByteOrder {
    pub(crate) fn from_marker(marker: &[u8]) -> Option<Self> {
        match marker {
            b"II" => Some(Self::Little),
            b"MM" => Some(Self::Big),
            _ => None,
        }
    }

    pub(crate) fn u16(self, bytes: [u8; 2]) -> u16 {
        match self {
            Self::Little => u16::from_le_bytes(bytes),
            Self::Big => u16::from_be_bytes(bytes),
        }
    }

    pub(crate) fn u32(self, bytes: [u8; 4]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes(bytes),
            Self::Big => u32::from_be_bytes(bytes),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum RationalKind {
    Unsigned,
    Signed,
}

impl RationalKind {
    fn value_type(self) -> u16 {
        match self {
            Self::Unsigned => RATIONAL,
            Self::Signed => SIGNED_RATIONAL,
        }
    }

    fn ratio(self, numerator: u32, denominator: u32) -> f64 {
        let (numerator, denominator) = match self {
            Self::Unsigned => (f64::from(numerator), f64::from(denominator)),
            Self::Signed => (f64::from(numerator as i32), f64::from(denominator as i32)),
        };
        match denominator == 0.0 {
            true => f64::NAN,
            false => numerator / denominator,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Magic {
    Tiff,
    OlympusOrf,
    PanasonicRw2,
}

impl Magic {
    fn of(value: u16) -> Option<Self> {
        match value {
            TIFF_MAGIC => Some(Self::Tiff),
            OLYMPUS_ORF_MAGIC | OLYMPUS_ORF_SPORT_MAGIC => Some(Self::OlympusOrf),
            PANASONIC_RW2_MAGIC => Some(Self::PanasonicRw2),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Tiff {
    pub(crate) base: u64,
    pub(crate) byte_order: ByteOrder,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TiffHeader {
    pub(crate) tiff: Tiff,
    pub(crate) first_ifd_offset: u32,
    pub(crate) magic: Magic,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry {
    tag: u16,
    value_type: u16,
    value_count: u32,
    pub(crate) value_position: u64,
}

impl Entry {
    fn bytes_per_value(&self) -> u64 {
        match self.value_type {
            SHORT | SIGNED_SHORT => U16_BYTES as u64,
            LONG | SIGNED_LONG | FLOAT | IFD => U32_BYTES as u64,
            RATIONAL | SIGNED_RATIONAL | DOUBLE => U64_BYTES as u64,
            _ => 1,
        }
    }

    pub(crate) fn byte_length(&self) -> u64 {
        u64::from(self.value_count) * self.bytes_per_value()
    }

    pub(crate) fn holds_one_value(&self) -> bool {
        self.value_count == 1
    }

    pub(crate) fn holds_bytes(&self) -> bool {
        self.value_type == UNDEFINED
    }
}

#[derive(Debug, Default)]
pub(crate) struct Ifd {
    entries: Vec<Entry>,
    pub(crate) next_ifd_offset: u32,
}

impl Ifd {
    pub(crate) fn entry(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.tag == tag)
    }
}

impl Tiff {
    pub(crate) fn open(source: &mut impl Source, base: u64) -> Result<TiffHeader> {
        let header = read_header_bytes(source, base)?;
        let byte_order = parse_byte_order(&header)?;
        let magic = Magic::of(byte_order.u16(u16_bytes_at(&header, TIFF_MAGIC_POSITION)))
            .ok_or(Error::NotTiff)?;
        Ok(TiffHeader {
            tiff: Self { base, byte_order },
            first_ifd_offset: byte_order.u32(u32_bytes_at(&header, FIRST_IFD_OFFSET_POSITION)),
            magic,
        })
    }

    pub(crate) fn sub_ifd_offset(
        &self,
        source: &mut impl Source,
        ifd: &Ifd,
        tag: u16,
    ) -> Result<Option<u32>> {
        match ifd.entry(tag) {
            Some(entry) if entry.holds_bytes() => Ok(entry
                .value_position
                .checked_sub(self.base)
                .and_then(|offset| u32::try_from(offset).ok())),
            Some(_) => self.first_unsigned_value(source, ifd, tag),
            None => Ok(None),
        }
    }

    pub(crate) fn read_ifd(&self, source: &mut impl Source, offset: u32) -> Result<Ifd> {
        let ifd_start = self.base + u64::from(offset);
        let entry_count = self.read_entry_count(source, ifd_start)?;
        let entries = self.read_entries(source, ifd_start, entry_count)?;
        let next_ifd_offset = self.read_next_ifd_offset(source, ifd_start, entry_count)?;
        Ok(Ifd {
            entries,
            next_ifd_offset,
        })
    }

    pub(crate) fn read_unsigned_values(
        &self,
        source: &mut impl Source,
        entry: &Entry,
    ) -> Result<Vec<u32>> {
        self.read_unsigned_values_up_to(source, entry, MAX_NUMERIC_VALUES)
    }

    pub(crate) fn read_unsigned_values_up_to(
        &self,
        source: &mut impl Source,
        entry: &Entry,
        longest_accepted: u32,
    ) -> Result<Vec<u32>> {
        let value_count = entry.value_count.min(longest_accepted);
        (0..u64::from(value_count))
            .map(|value_index| {
                let position = entry.value_position + value_index * entry.bytes_per_value();
                self.read_unsigned_value(source, entry.value_type, position)
            })
            .collect()
    }

    pub(crate) fn read_rationals(
        &self,
        source: &mut impl Source,
        ifd: &Ifd,
        tag: u16,
    ) -> Result<Option<Vec<f64>>> {
        self.read_ratios(source, ifd, tag, RationalKind::Unsigned)
    }

    pub(crate) fn read_signed_rationals(
        &self,
        source: &mut impl Source,
        ifd: &Ifd,
        tag: u16,
    ) -> Result<Option<Vec<f64>>> {
        self.read_ratios(source, ifd, tag, RationalKind::Signed)
    }

    pub(crate) fn read_bytes(
        &self,
        source: &mut impl Source,
        ifd: &Ifd,
        tag: u16,
        longest_accepted: u64,
    ) -> Result<Option<Vec<u8>>> {
        let Some(entry) = ifd
            .entry(tag)
            .filter(|entry| entry.byte_length() <= longest_accepted)
        else {
            return Ok(None);
        };
        let mut value_bytes = vec![0; entry.byte_length() as usize];
        let read = none_if_damaged(source.read_at(entry.value_position, &mut value_bytes))?;
        Ok(read.map(|()| value_bytes))
    }

    fn read_ratios(
        &self,
        source: &mut impl Source,
        ifd: &Ifd,
        tag: u16,
        kind: RationalKind,
    ) -> Result<Option<Vec<f64>>> {
        let Some(entry) = ifd
            .entry(tag)
            .filter(|entry| entry.value_type == kind.value_type())
        else {
            return Ok(None);
        };
        let value_count = u64::from(entry.value_count.min(MAX_NUMERIC_VALUES));
        let ratios = (0..value_count)
            .map(|value_index| {
                let position = entry.value_position + value_index * entry.bytes_per_value();
                let numerator = self.read_u32(source, position)?;
                let denominator = self.read_u32(source, position + U32_BYTES as u64)?;
                Ok(kind.ratio(numerator, denominator))
            })
            .collect::<Result<Vec<f64>>>();
        none_if_damaged(ratios)
    }

    pub(crate) fn first_unsigned_value(
        &self,
        source: &mut impl Source,
        ifd: &Ifd,
        tag: u16,
    ) -> Result<Option<u32>> {
        let Some(entry) = ifd.entry(tag) else {
            return Ok(None);
        };
        let values = none_if_damaged(self.read_unsigned_values(source, entry))?;
        Ok(values.and_then(|values| values.first().copied()))
    }

    pub(crate) fn read_text(
        &self,
        source: &mut impl Source,
        ifd: &Ifd,
        tag: u16,
    ) -> Result<Option<String>> {
        let Some(entry) = ifd.entry(tag) else {
            return Ok(None);
        };
        let mut value_bytes = vec![0; entry.byte_length().min(MAX_TEXT_LENGTH) as usize];
        let read = none_if_damaged(source.read_at(entry.value_position, &mut value_bytes))?;
        Ok(read.and_then(|()| non_blank_text_before_nul(&value_bytes)))
    }

    fn read_u16(&self, source: &mut impl Source, position: u64) -> Result<u16> {
        let mut bytes = [0; U16_BYTES];
        source.read_at(position, &mut bytes)?;
        Ok(self.byte_order.u16(bytes))
    }

    fn read_u32(&self, source: &mut impl Source, position: u64) -> Result<u32> {
        let mut bytes = [0; U32_BYTES];
        source.read_at(position, &mut bytes)?;
        Ok(self.byte_order.u32(bytes))
    }

    fn read_unsigned_value(
        &self,
        source: &mut impl Source,
        value_type: u16,
        position: u64,
    ) -> Result<u32> {
        match value_type {
            BYTE | UNDEFINED => {
                let mut byte = [0];
                source.read_at(position, &mut byte)?;
                Ok(u32::from(byte[0]))
            }
            SHORT => self.read_u16(source, position).map(u32::from),
            LONG | IFD => self.read_u32(source, position),
            _ => Err(Error::Corrupt("unexpected value type")),
        }
    }

    fn read_entry_count(&self, source: &mut impl Source, ifd_start: u64) -> Result<u16> {
        let entry_count = self.read_u16(source, ifd_start)?;
        if entry_count > MAX_IFD_ENTRIES {
            return Err(Error::Corrupt("implausible IFD entry count"));
        }
        Ok(entry_count)
    }

    fn read_entries(
        &self,
        source: &mut impl Source,
        ifd_start: u64,
        entry_count: u16,
    ) -> Result<Vec<Entry>> {
        let first_entry_start = ifd_start + ENTRY_COUNT_BYTES as u64;
        let mut entry_table = vec![0; usize::from(entry_count) * ENTRY_LENGTH];
        source.read_at(first_entry_start, &mut entry_table)?;
        let entries = entry_table
            .as_chunks::<ENTRY_LENGTH>()
            .0
            .iter()
            .enumerate()
            .map(|(entry_index, entry_bytes)| {
                let entry_start = first_entry_start + (entry_index * ENTRY_LENGTH) as u64;
                self.parse_entry(entry_bytes, entry_start)
            })
            .collect::<Vec<Entry>>();
        debug_assert_eq!(entries.len(), usize::from(entry_count));
        Ok(entries)
    }

    fn parse_entry(&self, entry_bytes: &[u8; ENTRY_LENGTH], entry_start: u64) -> Entry {
        let mut entry = Entry {
            tag: self
                .byte_order
                .u16(u16_bytes_at(entry_bytes, ENTRY_TAG_OFFSET)),
            value_type: self
                .byte_order
                .u16(u16_bytes_at(entry_bytes, ENTRY_TYPE_OFFSET)),
            value_count: self
                .byte_order
                .u32(u32_bytes_at(entry_bytes, ENTRY_COUNT_OFFSET)),
            value_position: entry_start + ENTRY_VALUE_OFFSET as u64,
        };
        if entry.byte_length() > INLINE_VALUE_LENGTH {
            entry.value_position = self.base
                + u64::from(
                    self.byte_order
                        .u32(u32_bytes_at(entry_bytes, ENTRY_VALUE_OFFSET)),
                );
        }
        entry
    }

    fn read_next_ifd_offset(
        &self,
        source: &mut impl Source,
        ifd_start: u64,
        entry_count: u16,
    ) -> Result<u32> {
        let pointer_position =
            ifd_start + ENTRY_COUNT_BYTES as u64 + u64::from(entry_count) * ENTRY_LENGTH as u64;
        match self.read_u32(source, pointer_position) {
            Ok(next_ifd_offset) => Ok(next_ifd_offset),
            // Some writers truncate the next-IFD pointer, which ends the chain.
            Err(Error::Corrupt(_)) => Ok(0),
            Err(read_failure) => Err(read_failure),
        }
    }
}

fn u16_bytes_at<const N: usize>(bytes: &[u8; N], offset: usize) -> [u8; U16_BYTES] {
    [bytes[offset], bytes[offset + 1]]
}

fn u32_bytes_at<const N: usize>(bytes: &[u8; N], offset: usize) -> [u8; U32_BYTES] {
    [
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ]
}

fn read_header_bytes(source: &mut impl Source, base: u64) -> Result<[u8; TIFF_HEADER_BYTES]> {
    let mut header = [0; TIFF_HEADER_BYTES];
    match source.read_at(base, &mut header) {
        Ok(()) => Ok(header),
        Err(Error::Corrupt(_)) => Err(Error::NotTiff),
        Err(failure) => Err(failure),
    }
}

fn parse_byte_order(header: &[u8; TIFF_HEADER_BYTES]) -> Result<ByteOrder> {
    ByteOrder::from_marker(&header[..BYTE_ORDER_MARKER_BYTES]).ok_or(Error::NotTiff)
}

fn non_blank_text_before_nul(value_bytes: &[u8]) -> Option<String> {
    let text_length = value_bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(value_bytes.len());
    let text = String::from_utf8_lossy(&value_bytes[..text_length])
        .trim()
        .to_owned();
    (!text.is_empty()).then_some(text)
}

pub(crate) fn none_if_damaged<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::Io(failure)) => Err(Error::Io(failure)),
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn a_zero_length_read_at_the_end_of_whole_pages_loads_no_page() {
        let file_length = PAGE_LENGTH * 2;
        let mut reader = Cursor::new(vec![0u8; file_length as usize]);
        let mut source = PagedSource::new(&mut reader).unwrap();

        source.read_at(file_length, &mut []).unwrap();

        assert!(source.loaded_pages.is_empty());
    }
}
