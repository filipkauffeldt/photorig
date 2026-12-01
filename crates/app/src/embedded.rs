use cull_core::Orientation;
use memchr::{memchr_iter, memmem};

const ORIENTATION_TAG: u16 = 0x0112;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EmbeddedJpeg {
    pub(crate) offset: usize,
    pub(crate) length: usize,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl EmbeddedJpeg {
    pub(crate) fn longest_edge(&self) -> u32 {
        self.width.max(self.height)
    }

    pub(crate) fn slice_of<'bytes>(&self, bytes: &'bytes [u8]) -> &'bytes [u8] {
        &bytes[self.offset..self.offset + self.length]
    }
}

pub(crate) fn complete_jpegs(bytes: &[u8]) -> Vec<EmbeddedJpeg> {
    let start_of_image = memmem::Finder::new(&[0xff, 0xd8, 0xff]);
    let mut found = Vec::new();
    let mut search_from = 0;
    while let Some(distance) = start_of_image.find(&bytes[search_from..]) {
        let offset = search_from + distance;
        match measure_jpeg(&bytes[offset..]) {
            Some((length, width, height)) => {
                found.push(EmbeddedJpeg {
                    offset,
                    length,
                    width,
                    height,
                });
                search_from = offset + length;
            }
            None => search_from = offset + 2,
        }
    }
    found
}

fn measure_jpeg(bytes: &[u8]) -> Option<(usize, u32, u32)> {
    let (scan_start, width, height) = walk_headers(bytes)?;
    let scan = bytes.get(scan_start..)?;
    // Entropy-coded data stuffs every 0xFF, so the first FF D9 after the scan header ends it.
    let end = memchr_iter(0xff, scan).find(|&at| scan.get(at + 1) == Some(&0xd9))?;
    Some((scan_start + end + 2, width, height))
}

fn walk_headers(bytes: &[u8]) -> Option<(usize, u32, u32)> {
    let mut position = 2;
    let mut dimensions = None;
    loop {
        if *bytes.get(position)? != 0xff {
            return None;
        }
        let marker = *bytes.get(position + 1)?;
        match marker {
            0xff => position += 1,
            0x01 | 0xd0..=0xd7 => position += 2,
            0xd8 | 0xd9 => return None,
            _ => {
                let segment_length = usize::from(big_endian_u16(bytes, position + 2)?);
                if is_start_of_frame(marker) {
                    let height = big_endian_u16(bytes, position + 5)?;
                    let width = big_endian_u16(bytes, position + 7)?;
                    dimensions = Some((u32::from(width), u32::from(height)));
                }
                position += 2 + segment_length;
                if marker == 0xda {
                    let (width, height) = dimensions?;
                    return Some((position, width, height));
                }
            }
        }
    }
}

fn is_start_of_frame(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc)
}

fn big_endian_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn tiff_orientation(tiff: &[u8]) -> Option<Orientation> {
    let little_endian = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |at: usize| -> Option<u16> {
        let raw: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if little_endian {
            u16::from_le_bytes(raw)
        } else {
            u16::from_be_bytes(raw)
        })
    };
    let read_u32 = |at: usize| -> Option<u32> {
        let raw: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if little_endian {
            u32::from_le_bytes(raw)
        } else {
            u32::from_be_bytes(raw)
        })
    };
    let first_directory = read_u32(4)? as usize;
    let entry_count = usize::from(read_u16(first_directory)?);
    (0..entry_count)
        .map(|index| first_directory + 2 + index * 12)
        .find(|&entry| read_u16(entry) == Some(ORIENTATION_TAG))
        .and_then(|entry| read_u16(entry + 8))
        .map(Orientation::from_exif)
}

pub(crate) fn jpeg_orientation(jpeg: &[u8]) -> Option<Orientation> {
    let mut position = 2;
    while jpeg.get(position) == Some(&0xff) {
        let marker = *jpeg.get(position + 1)?;
        if marker == 0xda {
            break;
        }
        let segment_length = usize::from(big_endian_u16(jpeg, position + 2)?);
        let payload = jpeg.get(position + 4..position + 2 + segment_length)?;
        if marker == 0xe1
            && let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
        {
            return tiff_orientation(tiff);
        }
        position += 2 + segment_length;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn structural_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0xff, 0xd9];
        jpeg.extend([0xff, 0xc0, 0x00, 0x0b, 8]);
        jpeg.extend(height.to_be_bytes());
        jpeg.extend(width.to_be_bytes());
        jpeg.extend([1, 1, 0x11, 0]);
        jpeg.extend([0xff, 0xda, 0x00, 0x02]);
        jpeg.extend([0x12, 0xff, 0x00, 0x34, 0xff, 0xd9]);
        jpeg
    }

    #[test]
    fn finds_each_embedded_jpeg_with_its_size() {
        let small = structural_jpeg(640, 424);
        let large = structural_jpeg(6048, 4024);
        let mut file = b"II*\0junk\xff\xd8\xffnot a jpeg".to_vec();
        let small_offset = file.len();
        file.extend(&small);
        file.extend([0u8; 7]);
        let large_offset = file.len();
        file.extend(&large);

        let found = complete_jpegs(&file);

        let expected = [
            (small_offset, small.len(), 640, 424),
            (large_offset, large.len(), 6048, 4024),
        ];
        let actual: Vec<_> = found
            .iter()
            .map(|jpeg| (jpeg.offset, jpeg.length, jpeg.width, jpeg.height))
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn leaves_out_a_jpeg_cut_off_by_a_prefix_read() {
        let jpeg = structural_jpeg(640, 424);

        assert_eq!(complete_jpegs(&jpeg[..jpeg.len() - 1]), []);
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
