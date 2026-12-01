//! The slice of TIFF that NEF uses: headers in either byte order, IFDs and their values.
//!
//! All offsets inside a TIFF stream are relative to a `base`: 0 for the file itself, and the
//! start of the embedded header for the Nikon MakerNote. Every read is bounds-checked, since
//! cards and half-copied files do produce garbage.

use std::io::{Read, Seek, SeekFrom};

use crate::{Error, Result};

/// Random access over a file or a buffer.
pub(crate) trait Source {
    fn len(&self) -> u64;
    /// Fill `buf` from `offset`. Reading past the end is `Corrupt`.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()>;

    fn contains(&self, offset: u64, len: u64) -> bool {
        offset.checked_add(len).is_some_and(|end| end <= self.len())
    }
}

const PAST_END: Error = Error::Corrupt("offset past the end of the file");

pub(crate) struct SliceSource<'a>(pub &'a [u8]);

impl Source for SliceSource<'_> {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        if !self.contains(offset, buf.len() as u64) {
            return Err(PAST_END);
        }
        let start = offset as usize;
        buf.copy_from_slice(&self.0[start..start + buf.len()]);
        Ok(())
    }
}

/// Reads a stream in small pages and keeps them, so that parsing a header costs a handful of
/// reads instead of one per value, and far less than reading everything up to the last IFD.
pub(crate) struct PagedSource<'a, R> {
    reader: &'a mut R,
    len: u64,
    pages: Vec<(u64, Vec<u8>)>,
}

const PAGE: u64 = 16 * 1024;

impl<'a, R: Read + Seek> PagedSource<'a, R> {
    pub fn new(reader: &'a mut R) -> Result<Self> {
        let len = reader.seek(SeekFrom::End(0))?;
        Ok(Self {
            reader,
            len,
            pages: Vec::new(),
        })
    }

    fn page(&mut self, index: u64) -> Result<&[u8]> {
        let at = match self.pages.iter().position(|(i, _)| *i == index) {
            Some(at) => at,
            None => {
                let start = index * PAGE;
                let mut data = vec![0; PAGE.min(self.len - start) as usize];
                self.reader.seek(SeekFrom::Start(start))?;
                self.reader.read_exact(&mut data)?;
                self.pages.push((index, data));
                self.pages.len() - 1
            }
        };
        Ok(&self.pages[at].1)
    }
}

impl<R: Read + Seek> Source for PagedSource<'_, R> {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<()> {
        if !self.contains(offset, buf.len() as u64) {
            return Err(PAST_END);
        }
        let mut done = 0;
        while done < buf.len() {
            let pos = offset + done as u64;
            let page = self.page(pos / PAGE)?;
            let from = (pos % PAGE) as usize;
            let n = (page.len() - from).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&page[from..from + n]);
            done += n;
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
    pub fn u16(self, b: [u8; 2]) -> u16 {
        match self {
            Self::Little => u16::from_le_bytes(b),
            Self::Big => u16::from_be_bytes(b),
        }
    }

    pub fn u32(self, b: [u8; 4]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes(b),
            Self::Big => u32::from_be_bytes(b),
        }
    }
}

/// One TIFF stream: where its offsets start from and how its numbers are stored.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tiff {
    pub base: u64,
    pub order: ByteOrder,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry {
    pub tag: u16,
    kind: u16,
    count: u32,
    /// Absolute position of the value bytes (inside the entry itself when they fit in 4).
    pub value_at: u64,
}

impl Entry {
    fn unit(&self) -> u64 {
        match self.kind {
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        }
    }

    pub fn byte_len(&self) -> u64 {
        u64::from(self.count) * self.unit()
    }
}

#[derive(Debug, Default)]
pub(crate) struct Ifd {
    entries: Vec<Entry>,
    /// Offset of the next IFD in the chain, relative to the base. 0 ends the chain.
    pub next: u32,
}

impl Ifd {
    pub fn get(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }
}

/// Real IFDs have tens of entries; a huge count means we are reading noise.
const MAX_ENTRIES: u16 = 1024;
/// Longest numeric array we ever look at (SubIFD lists, BitsPerSample).
const MAX_VALUES: u32 = 64;
const MAX_TEXT: u64 = 256;

impl Tiff {
    /// Parse the 8-byte header at `base`; returns the stream and the first IFD's offset.
    pub fn open(src: &mut impl Source, base: u64) -> Result<(Self, u32)> {
        let mut head = [0; 8];
        src.read_at(base, &mut head).map_err(|e| match e {
            Error::Corrupt(_) => Error::NotTiff,
            other => other,
        })?;
        let order = match &head[..2] {
            b"II" => ByteOrder::Little,
            b"MM" => ByteOrder::Big,
            _ => return Err(Error::NotTiff),
        };
        if order.u16([head[2], head[3]]) != 42 {
            return Err(Error::NotTiff);
        }
        let first = order.u32([head[4], head[5], head[6], head[7]]);
        Ok((Self { base, order }, first))
    }

    fn u16_at(&self, src: &mut impl Source, at: u64) -> Result<u16> {
        let mut b = [0; 2];
        src.read_at(at, &mut b)?;
        Ok(self.order.u16(b))
    }

    fn u32_at(&self, src: &mut impl Source, at: u64) -> Result<u32> {
        let mut b = [0; 4];
        src.read_at(at, &mut b)?;
        Ok(self.order.u32(b))
    }

    pub fn ifd(&self, src: &mut impl Source, offset: u32) -> Result<Ifd> {
        let start = self.base + u64::from(offset);
        let count = self.u16_at(src, start)?;
        if count > MAX_ENTRIES {
            return Err(Error::Corrupt("implausible IFD entry count"));
        }
        let mut raw = vec![0; usize::from(count) * 12];
        src.read_at(start + 2, &mut raw)?;
        let mut entries = Vec::with_capacity(count.into());
        for (i, e) in raw.as_chunks::<12>().0.iter().enumerate() {
            let mut entry = Entry {
                tag: self.order.u16([e[0], e[1]]),
                kind: self.order.u16([e[2], e[3]]),
                count: self.order.u32([e[4], e[5], e[6], e[7]]),
                value_at: start + 2 + i as u64 * 12 + 8,
            };
            if entry.byte_len() > 4 {
                entry.value_at = self.base + u64::from(self.order.u32([e[8], e[9], e[10], e[11]]));
            }
            entries.push(entry);
        }
        // Some writers truncate the next-IFD pointer; treat that as the end of the chain.
        let next = self
            .u32_at(src, start + 2 + u64::from(count) * 12)
            .unwrap_or(0);
        Ok(Ifd { entries, next })
    }

    /// The entry's values as unsigned integers (BYTE, SHORT, LONG or IFD).
    pub fn uints(&self, src: &mut impl Source, entry: &Entry) -> Result<Vec<u32>> {
        let n = entry.count.min(MAX_VALUES);
        (0..u64::from(n))
            .map(|i| {
                let at = entry.value_at + i * entry.unit();
                match entry.kind {
                    1 | 7 => {
                        let mut b = [0];
                        src.read_at(at, &mut b)?;
                        Ok(u32::from(b[0]))
                    }
                    3 => self.u16_at(src, at).map(u32::from),
                    4 | 13 => self.u32_at(src, at),
                    _ => Err(Error::Corrupt("unexpected value type")),
                }
            })
            .collect()
    }

    /// First value of `tag` as an unsigned integer, if present and readable.
    pub fn uint(&self, src: &mut impl Source, ifd: &Ifd, tag: u16) -> Result<Option<u32>> {
        match ifd.get(tag) {
            Some(e) => Ok(lenient(self.uints(src, e))?.and_then(|v| v.first().copied())),
            None => Ok(None),
        }
    }

    /// An ASCII value cut at the first NUL and trimmed; `None` when missing or blank.
    pub fn text(&self, src: &mut impl Source, ifd: &Ifd, tag: u16) -> Result<Option<String>> {
        let Some(e) = ifd.get(tag) else {
            return Ok(None);
        };
        let mut raw = vec![0; e.byte_len().min(MAX_TEXT) as usize];
        if lenient(src.read_at(e.value_at, &mut raw))?.is_none() {
            return Ok(None);
        }
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let text = String::from_utf8_lossy(&raw[..end]).trim().to_owned();
        Ok((!text.is_empty()).then_some(text))
    }
}

/// Skip over damaged parts of a file, but never hide an I/O failure: a flaky card reader
/// must not look like a file that merely lacks a tag.
pub(crate) fn lenient<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(Error::Io(e)) => Err(Error::Io(e)),
        Err(_) => Ok(None),
    }
}
