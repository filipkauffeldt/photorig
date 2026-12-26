use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use photorig_core::is_picture_path;
use photorig_preview::{Picture, PictureHeader, decode_picture, read_picture_header};

const MOST_PIXELS_OF_A_SMALL_PICTURE: u64 = 16_000_000;

// Decoding a large one takes seconds and hundreds of megabytes, so they take turns.
static LARGE_PICTURE_TURN: Mutex<()> = Mutex::new(());

pub(crate) fn header_of(path: &Path) -> photorig_preview::Result<PictureHeader> {
    read_picture_header(File::open(path)?)
}

pub(crate) fn is_large_picture(path: &Path) -> bool {
    is_picture_path(path)
        && header_of(path).is_ok_and(|header| {
            let (width, height) = header.size;
            u64::from(width) * u64::from(height) > MOST_PIXELS_OF_A_SMALL_PICTURE
        })
}

pub(crate) fn decode_while_wanted(
    path: &Path,
    long_edge: Option<u32>,
    is_wanted: &dyn Fn() -> bool,
) -> photorig_preview::Result<Picture> {
    let _turn = is_large_picture(path).then(wait_for_the_large_picture_turn);
    let file = ReadWhileWanted {
        file: File::open(path)?,
        is_wanted,
    };
    decode_picture(file, long_edge)
}

fn wait_for_the_large_picture_turn() -> MutexGuard<'static, ()> {
    LARGE_PICTURE_TURN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

// Every decoder reads as it unpacks, so failing a read stops it.
struct ReadWhileWanted<'a> {
    file: File,
    is_wanted: &'a dyn Fn() -> bool,
}

impl Read for ReadWhileWanted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !(self.is_wanted)() {
            return Err(io::Error::other("the picture is no longer wanted"));
        }
        self.file.read(buffer)
    }
}

impl Seek for ReadWhileWanted<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::borrow::Cow;

    use super::*;

    pub(crate) const PSD_RGB: u16 = 3;
    pub(crate) const PSD_CMYK: u16 = 4;

    pub(crate) fn hold_the_large_picture_turn() -> MutexGuard<'static, ()> {
        wait_for_the_large_picture_turn()
    }

    pub(crate) fn png_of(
        (width, height): (u32, u32),
        pixel: &[u8],
        icc_profile: Option<Vec<u8>>,
        exif_tiff: Option<&[u8]>,
    ) -> Vec<u8> {
        let mut info = png::Info::with_size(width, height);
        info.color_type = match pixel.len() {
            1 => png::ColorType::Grayscale,
            _ => png::ColorType::Rgb,
        };
        info.bit_depth = png::BitDepth::Eight;
        info.icc_profile = icc_profile.map(Cow::Owned);
        let mut bytes = Vec::new();
        let encoder = png::Encoder::with_info(&mut bytes, info).unwrap();
        let mut writer = encoder.write_header().unwrap();
        if let Some(exif_tiff) = exif_tiff {
            writer.write_chunk(png::chunk::eXIf, exif_tiff).unwrap();
        }
        let pixels = pixel.repeat((width * height) as usize);
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        bytes
    }

    pub(crate) fn grey_tiff_of(width: u32, height: u32, grey: u8) -> Vec<u8> {
        // Tag numbers and field types: TIFF 6.0, sections 2 and 8.
        const SHORT: u16 = 3;
        const LONG: u16 = 4;
        const ENTRIES: u32 = 9;
        let pixels_at = 8 + 2 + ENTRIES * 12 + 4;
        let entries = [
            (256, LONG, width),
            (257, LONG, height),
            (258, SHORT, 8),
            (259, SHORT, 1),
            (262, SHORT, 1),
            (273, LONG, pixels_at),
            (277, SHORT, 1),
            (278, LONG, height),
            (279, LONG, width * height),
        ];
        let mut bytes = b"II*\0\x08\0\0\0".to_vec();
        bytes.extend((ENTRIES as u16).to_le_bytes());
        for (tag, field_type, value) in entries {
            bytes.extend(u16::to_le_bytes(tag));
            bytes.extend(field_type.to_le_bytes());
            bytes.extend(1_u32.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0; 4]);
        bytes.resize(bytes.len() + (width * height) as usize, grey);
        bytes
    }

    // Grayscale, with no layers and its merged picture stored as it is.
    pub(crate) fn grey_psd_of(width: u32, height: u32, grey: u8, exif: Option<&[u8]>) -> Vec<u8> {
        let mut resources = Vec::new();
        if let Some(exif) = exif {
            // Adobe Photoshop File Formats: "Image Resource Blocks"; 1058 is the EXIF data.
            resources.extend(b"8BIM\x04\x22\0\0");
            resources.extend((exif.len() as u32).to_be_bytes());
            resources.extend(exif);
            resources.resize(resources.len().next_multiple_of(2), 0);
        }
        let mut bytes = b"8BPS\0\x01\0\0\0\0\0\0\0\x01".to_vec();
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([0, 8, 0, 1]);
        bytes.extend([0; 4]);
        bytes.extend((resources.len() as u32).to_be_bytes());
        bytes.extend(resources);
        bytes.extend([0; 6]);
        bytes.resize(bytes.len() + (width * height) as usize, grey);
        bytes
    }

    // No pixels follow: enough to be listed, sized and refused.
    pub(crate) fn psd_without_pixels(width: u32, height: u32, mode: u16) -> Vec<u8> {
        let channels: u16 = if mode == PSD_CMYK { 4 } else { 3 };
        let mut bytes = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
        bytes.extend(channels.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend(8_u16.to_be_bytes());
        bytes.extend(mode.to_be_bytes());
        bytes.extend([0; 14]);
        bytes
    }

    #[test]
    fn stops_reading_a_picture_that_is_no_longer_wanted() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.png");
        std::fs::write(&path, png_of((8, 8), &[1, 2, 3], None, None)).unwrap();

        assert!(decode_while_wanted(&path, None, &|| true).is_ok());
        assert!(decode_while_wanted(&path, None, &|| false).is_err());
    }
}
