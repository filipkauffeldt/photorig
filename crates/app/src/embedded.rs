//! Crude stand-in for `cull-preview`: find the JPEGs inside a file by walking their markers, and
//! read the EXIF orientation from a TIFF header. Replace with `cull-preview` once it lands.

use cull_core::Orientation;
use memchr::{memchr_iter, memmem};

/// One complete JPEG found in a byte buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Jpeg {
    pub offset: usize,
    pub len: usize,
    pub width: u32,
    pub height: u32,
}

impl Jpeg {
    pub fn long_edge(&self) -> u32 {
        self.width.max(self.height)
    }

    pub fn bytes<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.offset..self.offset + self.len]
    }
}

/// Every complete JPEG in `data`, in file order. A JPEG cut off by the end of the buffer is
/// left out, so a file prefix can be scanned.
pub fn jpegs(data: &[u8]) -> Vec<Jpeg> {
    let finder = memmem::Finder::new(&[0xff, 0xd8, 0xff]);
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = finder.find(&data[from..]) {
        let offset = from + at;
        match walk(&data[offset..]) {
            Some((len, width, height)) => {
                found.push(Jpeg {
                    offset,
                    len,
                    width,
                    height,
                });
                from = offset + len;
            }
            None => from = offset + 2,
        }
    }
    found
}

/// `(length, width, height)` of the JPEG starting at `data[0]`, if it is complete.
fn walk(data: &[u8]) -> Option<(usize, u32, u32)> {
    let mut pos = 2;
    let mut size = None;
    loop {
        if *data.get(pos)? != 0xff {
            return None;
        }
        let marker = *data.get(pos + 1)?;
        match marker {
            0xff => pos += 1,
            0x01 | 0xd0..=0xd7 => pos += 2,
            0xd8 | 0xd9 => return None,
            _ => {
                let len = be16(data, pos + 2)? as usize;
                // Start-of-frame markers, minus DHT, JPG and DAC which share the range.
                if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                    let height = be16(data, pos + 5)? as u32;
                    let width = be16(data, pos + 7)? as u32;
                    size = Some((width, height));
                }
                pos += 2 + len;
                if marker == 0xda {
                    break;
                }
            }
        }
    }
    // Entropy-coded data stuffs every 0xFF, so the first FF D9 ends the image.
    let rest = data.get(pos..)?;
    let end = memchr_iter(0xff, rest).find(|&i| rest.get(i + 1) == Some(&0xd9))?;
    let (width, height) = size?;
    Some((pos + end + 2, width, height))
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// Orientation from IFD0 of a TIFF stream (a NEF, or the payload of a JPEG's EXIF segment).
pub fn tiff_orientation(tiff: &[u8]) -> Option<Orientation> {
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let ifd = u32_at(4)? as usize;
    let entries = u16_at(ifd)? as usize;
    (0..entries)
        .map(|i| ifd + 2 + i * 12)
        .find(|&entry| u16_at(entry) == Some(0x0112))
        .and_then(|entry| u16_at(entry + 8))
        .map(Orientation::from_exif)
}

/// Orientation from a JPEG's APP1 EXIF segment.
pub fn jpeg_orientation(jpeg: &[u8]) -> Option<Orientation> {
    let mut pos = 2;
    while jpeg.get(pos) == Some(&0xff) {
        let marker = *jpeg.get(pos + 1)?;
        if marker == 0xda {
            break;
        }
        let len = be16(jpeg, pos + 2)? as usize;
        let payload = jpeg.get(pos + 4..pos + 2 + len)?;
        if marker == 0xe1
            && let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
        {
            return tiff_orientation(tiff);
        }
        pos += 2 + len;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A structurally valid JPEG (not decodable): SOI, APP0, SOF0, SOS, data, EOI.
    pub fn fake_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut j = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0xff, 0xd9];
        j.extend([0xff, 0xc0, 0x00, 0x0b, 8]);
        j.extend(height.to_be_bytes());
        j.extend(width.to_be_bytes());
        j.extend([1, 1, 0x11, 0]);
        j.extend([0xff, 0xda, 0x00, 0x02]);
        j.extend([0x12, 0xff, 0x00, 0x34, 0xff, 0xd9]);
        j
    }

    #[test]
    fn finds_each_embedded_jpeg_with_its_size() {
        let small = fake_jpeg(640, 424);
        let big = fake_jpeg(6048, 4024);
        let mut file = b"II*\0junk\xff\xd8\xffnot a jpeg".to_vec();
        let first = file.len();
        file.extend(&small);
        file.extend([0u8; 7]);
        let second = file.len();
        file.extend(&big);

        let found = jpegs(&file);

        assert_eq!(
            found,
            vec![
                Jpeg {
                    offset: first,
                    len: small.len(),
                    width: 640,
                    height: 424
                },
                Jpeg {
                    offset: second,
                    len: big.len(),
                    width: 6048,
                    height: 4024
                },
            ]
        );
    }

    #[test]
    fn a_jpeg_cut_off_by_a_prefix_read_is_left_out() {
        let jpeg = fake_jpeg(640, 424);

        assert_eq!(jpegs(&jpeg[..jpeg.len() - 1]), vec![]);
    }

    #[test]
    fn reads_orientation_in_both_byte_orders_and_from_exif() {
        let little = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
        let big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0";
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpeg.extend((2 + 6 + little.len() as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(little);

        assert_eq!(tiff_orientation(little), Some(Orientation::Rotate90));
        assert_eq!(tiff_orientation(big), Some(Orientation::Rotate270));
        assert_eq!(jpeg_orientation(&jpeg), Some(Orientation::Rotate90));
    }
}
