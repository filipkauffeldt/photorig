use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use photorig_core::Orientation;
use photorig_meta::read_jpeg_segments;
use photorig_preview::{RawInfo, RgbaImage, decode_jpeg, jpeg_embedded_preview, orient};

use crate::display_color::DisplayColors;
use crate::error::AppError;
use crate::library::preview_error;

struct HeaderFacts {
    orientation: Orientation,
    colors: DisplayColors,
}

pub(crate) fn decode_jpeg_thumbnail(
    path: &Path,
    longest_edge: u32,
) -> Result<(RgbaImage, DisplayColors), AppError> {
    let mut file = File::open(path).map_err(|source| read_failure(path, source))?;
    let header = read_header_facts(&mut file);
    let stored = decode_smallest_covering_picture(&mut file, path, longest_edge)?;
    Ok((orient(stored, header.orientation), header.colors))
}

fn read_header_facts(file: &mut File) -> HeaderFacts {
    let Ok(header) = read_jpeg_segments(BufReader::new(file)) else {
        return HeaderFacts {
            orientation: Orientation::Normal,
            colors: DisplayColors::default(),
        };
    };
    let exif = header
        .exif_tiff()
        .and_then(|tiff| RawInfo::from_bytes(tiff).ok());
    HeaderFacts {
        orientation: exif
            .as_ref()
            .map_or(Orientation::Normal, |info| info.orientation),
        colors: DisplayColors::of_jpeg_header(&header, exif.and_then(|info| info.color_space)),
    }
}

fn decode_smallest_covering_picture(
    file: &mut File,
    path: &Path,
    longest_edge: u32,
) -> Result<RgbaImage, AppError> {
    match decode_embedded_preview(file, longest_edge) {
        Some(preview_picture) => Ok(preview_picture),
        None => decode_whole_file(file, path, longest_edge),
    }
}

fn decode_embedded_preview(file: &mut File, longest_edge: u32) -> Option<RgbaImage> {
    let preview = jpeg_embedded_preview(file, longest_edge).ok()??;
    let preview_bytes = preview.read(file).ok()?;
    preview.decode(&preview_bytes, Some(longest_edge)).ok()
}

fn decode_whole_file(
    file: &mut File,
    path: &Path,
    longest_edge: u32,
) -> Result<RgbaImage, AppError> {
    let mut bytes = Vec::new();
    file.rewind()
        .and_then(|()| file.read_to_end(&mut bytes))
        .map_err(|source| read_failure(path, source))?;
    decode_jpeg(&bytes, Some(longest_edge)).map_err(|source| preview_error(path, source))
}

fn read_failure(path: &Path, source: std::io::Error) -> AppError {
    AppError::ReadFile {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display_color::tests::adobe_rgb_photo_in;
    use crate::facts::tests::jpeg_taken_with;
    use crate::library::Item;

    const START_OF_IMAGE_BYTES: usize = 2;
    const SEGMENT_HEADER_BYTES: usize = 4;
    const MPF_SIGNATURE: &[u8] = b"MPF\0";
    const MPF_HEADER_POSITION: usize =
        START_OF_IMAGE_BYTES + SEGMENT_HEADER_BYTES + MPF_SIGNATURE.len();
    const NUMBER_OF_IMAGES_TAG: u16 = 0xB001;
    const MP_ENTRY_TAG: u16 = 0xB002;
    const LONG_TYPE: u16 = 4;
    const UNDEFINED_TYPE: u16 = 7;
    const MP_ENTRY_BYTES: u32 = 16;
    const BASELINE_PRIMARY_ATTRIBUTES: u32 = 0x03_0000;
    const LARGE_THUMBNAIL_ATTRIBUTES: u32 = 0x01_0001;
    const TIFF_HEADER_BYTES: u32 = 8;
    const IFD_BYTES_WITH_TWO_ENTRIES: u32 = 2 + 2 * 12 + 4;
    const GREY_PRIMARY_EDGE: u32 = 48;
    const PREVIEW_SIZE: (u32, u32) = (24, 16);
    const PREVIEW_EDGE: u32 = 24;
    const ADOBE_PREVIEW_SIZE: (u32, u32) = (32, 24);

    fn blue_preview((width, height): (u32, u32)) -> Vec<u8> {
        let picture = RgbaImage {
            width,
            height,
            pixels: [0, 0, 200, 255].repeat((width * height) as usize),
        };
        photorig_preview::encode_jpeg(&picture, 90).unwrap()
    }

    fn mpf_app2_segment(
        primary_length: usize,
        preview_length: usize,
        preview_offset: usize,
    ) -> Vec<u8> {
        let entry = |attributes: u32, length: usize, offset: usize| {
            [attributes, length as u32, offset as u32, 0]
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        let mut tiff = b"II*\0".to_vec();
        tiff.extend(TIFF_HEADER_BYTES.to_le_bytes());
        tiff.extend(2u16.to_le_bytes());
        tiff.extend(NUMBER_OF_IMAGES_TAG.to_le_bytes());
        tiff.extend(LONG_TYPE.to_le_bytes());
        tiff.extend(1u32.to_le_bytes());
        tiff.extend(2u32.to_le_bytes());
        tiff.extend(MP_ENTRY_TAG.to_le_bytes());
        tiff.extend(UNDEFINED_TYPE.to_le_bytes());
        tiff.extend((2 * MP_ENTRY_BYTES).to_le_bytes());
        tiff.extend((TIFF_HEADER_BYTES + IFD_BYTES_WITH_TWO_ENTRIES).to_le_bytes());
        tiff.extend(0u32.to_le_bytes());
        tiff.extend(entry(BASELINE_PRIMARY_ATTRIBUTES, primary_length, 0));
        tiff.extend(entry(
            LARGE_THUMBNAIL_ATTRIBUTES,
            preview_length,
            preview_offset,
        ));
        let payload = [MPF_SIGNATURE, &tiff].concat();
        let length = u16::try_from(payload.len() + 2).unwrap();
        [&[0xFF, 0xE2], length.to_be_bytes().as_slice(), &payload].concat()
    }

    fn with_mpf_preview(primary: &[u8], preview: &[u8]) -> Vec<u8> {
        let segment_bytes = mpf_app2_segment(0, 0, 0).len();
        let primary_length = primary.len() + segment_bytes;
        let segment = mpf_app2_segment(
            primary_length,
            preview.len(),
            primary_length - MPF_HEADER_POSITION,
        );
        [
            &primary[..START_OF_IMAGE_BYTES],
            &segment,
            &primary[START_OF_IMAGE_BYTES..],
            preview,
        ]
        .concat()
    }

    fn photo_with_preview(folder: &Path, primary: &[u8], preview_size: (u32, u32)) -> Item {
        let path = folder.join("with-preview.jpg");
        std::fs::write(
            &path,
            with_mpf_preview(primary, &blue_preview(preview_size)),
        )
        .unwrap();
        Item::File {
            path,
            companion: None,
            voice_memo: None,
        }
    }

    fn grey_primary_turned_right() -> Vec<u8> {
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 6)
    }

    fn first_pixel(picture: &RgbaImage) -> [u8; 3] {
        [picture.pixels[0], picture.pixels[1], picture.pixels[2]]
    }

    #[test]
    fn draws_a_thumbnail_from_the_mpf_preview_when_it_covers_the_edge() {
        let folder = tempfile::tempdir().unwrap();
        let photo = photo_with_preview(folder.path(), &grey_primary_turned_right(), PREVIEW_SIZE);

        let (thumbnail, _) = photo
            .thumbnail_with_colors(PREVIEW_EDGE - 4, &|| true)
            .unwrap();

        let [red, _, blue] = first_pixel(&thumbnail);
        assert!(red < 60 && blue > 150, "not the blue preview");
    }

    #[test]
    fn turns_an_mpf_preview_like_the_primary_picture() {
        let folder = tempfile::tempdir().unwrap();
        let photo = photo_with_preview(folder.path(), &grey_primary_turned_right(), PREVIEW_SIZE);

        let (thumbnail, _) = photo
            .thumbnail_with_colors(PREVIEW_EDGE - 4, &|| true)
            .unwrap();

        assert_eq!((thumbnail.width, thumbnail.height), (13, 20));
    }

    #[test]
    fn decodes_the_primary_picture_when_the_mpf_preview_is_too_small() {
        let folder = tempfile::tempdir().unwrap();
        let photo = photo_with_preview(folder.path(), &grey_primary_turned_right(), PREVIEW_SIZE);

        let (thumbnail, _) = photo
            .thumbnail_with_colors(PREVIEW_EDGE + 8, &|| true)
            .unwrap();

        let [red, _, blue] = first_pixel(&thumbnail);
        assert!(
            red.abs_diff(90) < 10 && blue.abs_diff(90) < 10,
            "not the grey primary"
        );
        assert_eq!((thumbnail.width, thumbnail.height), (21, 32));
    }

    #[test]
    fn a_plain_jpeg_without_a_preview_is_decoded_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("plain.jpg");
        std::fs::write(&path, grey_primary_turned_right()).unwrap();

        let (thumbnail, _) = decode_jpeg_thumbnail(&path, GREY_PRIMARY_EDGE).unwrap();

        assert_eq!((thumbnail.width, thumbnail.height), (32, 48));
    }

    #[test]
    fn converts_an_mpf_preview_with_the_colors_of_the_primary_header() {
        let folder = tempfile::tempdir().unwrap();
        let adobe_rgb = std::fs::read(adobe_rgb_photo_in(folder.path()).path()).unwrap();
        let photo = photo_with_preview(folder.path(), &adobe_rgb, ADOBE_PREVIEW_SIZE);

        let (_, colors) = photo.thumbnail_with_colors(28, &|| true).unwrap();

        assert!(colors.changes_pixels());
    }

    #[test]
    fn reports_a_missing_file() {
        let folder = tempfile::tempdir().unwrap();

        let failure = decode_jpeg_thumbnail(&folder.path().join("gone.jpg"), 64);

        assert!(matches!(failure, Err(AppError::ReadFile { .. })));
    }
}
