use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use photorig_preview::{PreviewFormat, RawInfo, read_picture_header};

use crate::listing::FileKind;

const JPEG_START_OF_IMAGE: [u8; 2] = [0xFF, 0xD8];
const JPEG_APP1: u8 = 0xE1;
const JPEG_START_OF_SCAN: u8 = 0xDA;
const EXIF_SIGNATURE: &[u8] = b"Exif\0\0";

#[derive(Debug, Clone, Default)]
pub(crate) struct CaptureFacts {
    pub(crate) info: Option<RawInfo>,
    pub(crate) preview_jpeg: Option<Vec<u8>>,
}

pub(crate) fn read_capture_facts(
    kind: FileKind,
    file_bytes: &[u8],
    preview_long_edge: u32,
) -> CaptureFacts {
    if kind == FileKind::OtherPhoto {
        return read_picture_facts(Cursor::new(file_bytes));
    }
    let Some(tiff_bytes) = tiff_part_of(kind, file_bytes) else {
        return CaptureFacts::default();
    };
    let Ok(info) = RawInfo::from_bytes(tiff_bytes) else {
        return CaptureFacts::default();
    };
    let preview_jpeg = copy_preview_jpeg(&info, tiff_bytes, preview_long_edge);
    CaptureFacts {
        info: Some(info),
        preview_jpeg,
    }
}

pub(crate) fn read_header_facts(kind: FileKind, path: &Path) -> CaptureFacts {
    match kind {
        FileKind::Raw | FileKind::Heif => read_header_of_a_raw_or_heif(path),
        FileKind::Jpeg => std::fs::read(path)
            .map(|bytes| read_capture_facts(kind, &bytes, 0))
            .unwrap_or_default(),
        FileKind::OtherPhoto => File::open(path).map(read_picture_facts).unwrap_or_default(),
        FileKind::VoiceMemo | FileKind::CardSidecar | FileKind::Video | FileKind::Other => {
            CaptureFacts::default()
        }
    }
}

fn read_picture_facts(picture: impl Read + Seek) -> CaptureFacts {
    CaptureFacts {
        info: read_picture_header(picture).ok().map(|header| header.exif),
        preview_jpeg: None,
    }
}

fn read_header_of_a_raw_or_heif(path: &Path) -> CaptureFacts {
    let info = File::open(path)
        .ok()
        .and_then(|mut file| RawInfo::from_reader(&mut file).ok());
    CaptureFacts {
        info,
        preview_jpeg: None,
    }
}

fn tiff_part_of(kind: FileKind, file_bytes: &[u8]) -> Option<&[u8]> {
    match kind {
        FileKind::Raw | FileKind::Heif => Some(file_bytes),
        FileKind::Jpeg => exif_block_of_jpeg(file_bytes),
        FileKind::OtherPhoto
        | FileKind::VoiceMemo
        | FileKind::CardSidecar
        | FileKind::Video
        | FileKind::Other => None,
    }
}

fn copy_preview_jpeg(info: &RawInfo, tiff_bytes: &[u8], preview_long_edge: u32) -> Option<Vec<u8>> {
    let preview = info
        .preview_for(preview_long_edge)
        .filter(|preview| preview.format == PreviewFormat::Jpeg)?;
    preview.slice(tiff_bytes).ok().map(<[u8]>::to_vec)
}

fn exif_block_of_jpeg(jpeg: &[u8]) -> Option<&[u8]> {
    let mut segments = jpeg.strip_prefix(&JPEG_START_OF_IMAGE)?;
    while let [0xFF, marker, length_high, length_low, ..] = *segments {
        if marker == JPEG_START_OF_SCAN {
            return None;
        }
        let segment_end = 2 + usize::from(u16::from_be_bytes([length_high, length_low]));
        let payload = segments.get(4..segment_end)?;
        if marker == JPEG_APP1
            && let Some(tiff_bytes) = payload.strip_prefix(EXIF_SIGNATURE)
        {
            return Some(tiff_bytes);
        }
        segments = segments.get(segment_end..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
        let length = u16::try_from(payload.len() + 2).unwrap().to_be_bytes();
        [&[0xFF, marker], length.as_slice(), payload].concat()
    }

    #[test]
    fn finds_the_exif_block_behind_other_segments() {
        let jpeg = [
            JPEG_START_OF_IMAGE.to_vec(),
            segment(0xE0, b"JFIF\0"),
            segment(JPEG_APP1, b"Exif\0\0II*\0rest"),
        ]
        .concat();

        assert_eq!(exif_block_of_jpeg(&jpeg), Some(&b"II*\0rest"[..]));
    }

    fn tiff_naming_the_camera() -> Vec<u8> {
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend([1, 0]);
        tiff.extend([0x10, 0x01, 2, 0, 9, 0, 0, 0, 26, 0, 0, 0]);
        tiff.extend([0; 4]);
        tiff.extend(b"NIKON D5\0");
        tiff
    }

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let length = u32::try_from(body.len() + 8).unwrap();
        [&length.to_be_bytes()[..], kind, body].concat()
    }

    // ISO/IEC 23008-12: a HEIF of one item, its Exif block.
    fn heif_with_exif(tiff: &[u8]) -> Vec<u8> {
        let item = [&[0; 4][..], tiff].concat();
        let file_type = boxed(b"ftyp", b"heic\0\0\0\0");
        let meta = |item_position: usize| {
            let entry = boxed(b"infe", b"\x02\0\0\0\0\x01\0\0Exif\0");
            let entries = [&[0, 0, 0, 0, 0, 1][..], &entry].concat();
            let mut locations = vec![0, 0, 0, 0, 0x44, 0, 0, 1, 0, 1, 0, 0, 0, 1];
            locations.extend((item_position as u32).to_be_bytes());
            locations.extend((item.len() as u32).to_be_bytes());
            let tables = [boxed(b"iinf", &entries), boxed(b"iloc", &locations)].concat();
            boxed(b"meta", &[&[0; 4][..], &tables].concat())
        };
        let item_position = file_type.len() + meta(0).len() + 8;
        [file_type, meta(item_position), boxed(b"mdat", &item)].concat()
    }

    #[test]
    fn a_heif_gets_its_camera_from_its_exif_item() {
        let heif = heif_with_exif(&tiff_naming_the_camera());

        let facts = read_capture_facts(FileKind::Heif, &heif, 320);

        assert_eq!(
            facts.info.unwrap().camera.model.as_deref(),
            Some("NIKON D5")
        );
    }

    #[test]
    fn a_jpeg_gets_its_camera_from_its_exif_block() {
        let tiff = tiff_naming_the_camera();
        let jpeg = [
            JPEG_START_OF_IMAGE.to_vec(),
            segment(JPEG_APP1, &[EXIF_SIGNATURE, &tiff].concat()),
        ]
        .concat();

        let facts = read_capture_facts(FileKind::Jpeg, &jpeg, 320);

        assert_eq!(
            facts.info.unwrap().camera.model.as_deref(),
            Some("NIKON D5")
        );
    }

    #[test]
    fn a_truncated_or_foreign_file_has_no_exif_block() {
        assert_eq!(exif_block_of_jpeg(b"\xFF\xD8\xFF\xE1\x40\x00Exif"), None);
        assert_eq!(exif_block_of_jpeg(b"not a jpeg"), None);
    }
}
