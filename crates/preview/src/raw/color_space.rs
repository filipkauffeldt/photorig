use super::maker_note::{MakerNote, VendorNote};
use super::{Directories, ExifDirectory, olympus, tag};
use crate::Result;
use crate::tiff::{Source, none_if_damaged};

// CIPA DC-008: ColorSpace values, and InteroperabilityIndex R98 (sRGB) and R03 (Adobe RGB).
const EXIF_SRGB: u32 = 1;
const EXIF_UNCALIBRATED: u32 = 0xFFFF;
const OPTION_FILE_ADOBE_RGB: &str = "R03";
const DEFAULT_FILE_SRGB: &str = "R98";
const NIKON_SRGB: u32 = 1;
const NIKON_ADOBE_RGB: u32 = 2;
// https://exiftool.org/TagNames/Canon.html#Main
const CANON_SRGB: u32 = 1;
const CANON_ADOBE_RGB: u32 = 2;
const OLYMPUS_SRGB: u32 = 0;
// Olympus E-M1 ORF samples.
const OLYMPUS_ADOBE_RGB: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraColorSpace {
    Srgb,
    AdobeRgb,
    Uncalibrated,
}

pub(super) fn read_color_space(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<CameraColorSpace>> {
    let from_exif = match &directories.exif {
        Some(exif) => read_exif_color_space(source, exif)?,
        None => None,
    };
    if matches!(
        from_exif,
        Some(CameraColorSpace::Srgb | CameraColorSpace::AdobeRgb)
    ) {
        return Ok(from_exif);
    }
    let from_maker_note = read_maker_note_color_space(source, directories)?;
    Ok(from_maker_note.or(from_exif))
}

fn read_exif_color_space(
    source: &mut impl Source,
    exif: &ExifDirectory,
) -> Result<Option<CameraColorSpace>> {
    let stated = exif
        .tiff
        .first_unsigned_value(source, &exif.ifd, tag::COLOR_SPACE)?;
    let interoperability_index = read_interoperability_index(source, exif)?;
    Ok(color_space_from_exif(
        stated,
        interoperability_index.as_deref(),
    ))
}

fn read_interoperability_index(
    source: &mut impl Source,
    exif: &ExifDirectory,
) -> Result<Option<String>> {
    let Some(offset) =
        exif.tiff
            .first_unsigned_value(source, &exif.ifd, tag::INTEROPERABILITY_IFD)?
    else {
        return Ok(None);
    };
    let Some(interoperability_ifd) = none_if_damaged(exif.tiff.read_ifd(source, offset))? else {
        return Ok(None);
    };
    exif.tiff
        .read_text(source, &interoperability_ifd, tag::INTEROPERABILITY_INDEX)
}

fn color_space_from_exif(
    stated: Option<u32>,
    interoperability_index: Option<&str>,
) -> Option<CameraColorSpace> {
    match (stated, interoperability_index) {
        (_, Some(OPTION_FILE_ADOBE_RGB)) => Some(CameraColorSpace::AdobeRgb),
        (Some(EXIF_SRGB), _) | (None, Some(DEFAULT_FILE_SRGB)) => Some(CameraColorSpace::Srgb),
        (Some(EXIF_UNCALIBRATED), _) => Some(CameraColorSpace::Uncalibrated),
        _ => None,
    }
}

fn read_maker_note_color_space(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<CameraColorSpace>> {
    match &directories.vendor_note {
        Some(VendorNote::Nikon(note)) => read_nikon_color_space(source, note),
        Some(VendorNote::Olympus(note)) => read_olympus_color_space(source, note),
        Some(VendorNote::Canon(note)) => read_canon_color_space(source, note),
        Some(
            VendorNote::Pentax(_)
            | VendorNote::Panasonic(_)
            | VendorNote::Sony(_)
            | VendorNote::Fujifilm(_),
        )
        | None => Ok(None),
    }
}

fn read_nikon_color_space(
    source: &mut impl Source,
    note: &MakerNote,
) -> Result<Option<CameraColorSpace>> {
    let stated = note
        .tiff
        .first_unsigned_value(source, &note.ifd, tag::NIKON_COLOR_SPACE)?;
    Ok(match stated {
        Some(NIKON_SRGB) => Some(CameraColorSpace::Srgb),
        Some(NIKON_ADOBE_RGB) => Some(CameraColorSpace::AdobeRgb),
        _ => None,
    })
}

fn read_canon_color_space(
    source: &mut impl Source,
    note: &MakerNote,
) -> Result<Option<CameraColorSpace>> {
    let stated = note
        .tiff
        .first_unsigned_value(source, &note.ifd, tag::CANON_COLOR_SPACE)?;
    Ok(match stated {
        Some(CANON_SRGB) => Some(CameraColorSpace::Srgb),
        Some(CANON_ADOBE_RGB) => Some(CameraColorSpace::AdobeRgb),
        _ => None,
    })
}

fn read_olympus_color_space(
    source: &mut impl Source,
    note: &MakerNote,
) -> Result<Option<CameraColorSpace>> {
    Ok(match olympus::read_color_space_code(source, note)? {
        Some(OLYMPUS_SRGB) => Some(CameraColorSpace::Srgb),
        Some(OLYMPUS_ADOBE_RGB) => Some(CameraColorSpace::AdobeRgb),
        _ => None,
    })
}
