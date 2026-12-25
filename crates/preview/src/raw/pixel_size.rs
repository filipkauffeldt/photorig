use super::maker_note::VendorNote;
use super::{Directories, ExifDirectory, Preview, PreviewFormat, olympus, panasonic, tag};
use crate::Result;
use crate::tiff::{Ifd, Magic, Source, Tiff, none_if_damaged};

const FULL_RESOLUTION_IMAGE: u32 = 0;

pub(super) fn read_pixel_size(
    source: &mut impl Source,
    directories: &Directories,
    previews: &[Preview],
) -> Result<Option<(u32, u32)>> {
    // why: a DNG's crop is a fraction of this frame, and its Exif can describe the whole sensor
    if let Some(frame) = read_dng_frame_size(source, directories)? {
        return Ok(Some(frame));
    }
    if let Some(stated) = read_exif_pixel_dimensions(source, directories)? {
        return Ok(Some(stated));
    }
    if let Some(cropped) = read_vendor_crop_size(source, directories)? {
        return Ok(Some(cropped));
    }
    Ok(largest_jpeg_size(previews))
}

fn read_exif_pixel_dimensions(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<(u32, u32)>> {
    let Some(ExifDirectory { tiff, ifd }) = &directories.exif else {
        return Ok(None);
    };
    let width = tiff.first_unsigned_value(source, ifd, tag::PIXEL_X_DIMENSION)?;
    let height = tiff.first_unsigned_value(source, ifd, tag::PIXEL_Y_DIMENSION)?;
    Ok(plausible(width.zip(height)))
}

fn read_vendor_crop_size(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<(u32, u32)>> {
    let cropped = match (&directories.vendor_note, directories.magic) {
        (_, Magic::PanasonicRw2) => {
            panasonic::read_sensor_crop_size(source, directories.tiff, &directories.main_ifd)?
        }
        (Some(VendorNote::Olympus(note)), _) => olympus::read_crop_size(source, note)?,
        _ => None,
    };
    Ok(plausible(cropped))
}

fn read_dng_frame_size(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<(u32, u32)>> {
    let tiff = directories.tiff;
    let is_dng = directories.main_ifd.entry(tag::DNG_VERSION).is_some();
    if let Some(frame) = read_full_resolution_frame(source, tiff, &directories.main_ifd, is_dng)? {
        return Ok(Some(frame));
    }
    for offset in sub_ifd_offsets(source, tiff, &directories.main_ifd)? {
        let Some(sub_ifd) = none_if_damaged(tiff.read_ifd(source, offset))? else {
            continue;
        };
        if let Some(frame) = read_full_resolution_frame(source, tiff, &sub_ifd, is_dng)? {
            return Ok(Some(frame));
        }
    }
    Ok(None)
}

// DNG Specification, "DefaultUserCrop": it stands beside the raw image, the one of full resolution.
pub(super) fn full_resolution_ifd(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<Ifd>> {
    let tiff = directories.tiff;
    let mut offsets = vec![directories.main_ifd_offset];
    offsets.extend(sub_ifd_offsets(source, tiff, &directories.main_ifd)?);
    for offset in offsets {
        let Some(ifd) = none_if_damaged(tiff.read_ifd(source, offset))? else {
            continue;
        };
        if is_full_resolution_image(source, tiff, &ifd)? {
            return Ok(Some(ifd));
        }
    }
    Ok(None)
}

fn sub_ifd_offsets(source: &mut impl Source, tiff: Tiff, ifd: &Ifd) -> Result<Vec<u32>> {
    let Some(entry) = ifd.entry(tag::SUB_IFDS) else {
        return Ok(Vec::new());
    };
    let offsets = none_if_damaged(tiff.read_unsigned_values(source, entry))?;
    Ok(offsets.unwrap_or_default())
}

// DNG Specification, "DefaultCropSize" and "DefaultScale": the final picture is the default crop,
// scaled. Without that tag it is the whole active area.
fn read_full_resolution_frame(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    is_dng: bool,
) -> Result<Option<(u32, u32)>> {
    if !is_full_resolution_image(source, tiff, ifd)? {
        return Ok(None);
    }
    let mut frame = plausible(read_default_crop_size(source, tiff, ifd)?);
    if frame.is_none() && is_dng {
        frame = match plausible(read_active_area_size(source, tiff, ifd)?) {
            Some(active_area) => Some(active_area),
            None => plausible(read_image_size(source, tiff, ifd)?),
        };
    }
    let Some(frame) = frame else {
        return Ok(None);
    };
    Ok(plausible(Some(scaled_by_default_scale(
        source, tiff, ifd, frame,
    )?)))
}

fn read_active_area_size(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
) -> Result<Option<(u32, u32)>> {
    let Some(entry) = ifd.entry(tag::ACTIVE_AREA) else {
        return Ok(None);
    };
    let edges = none_if_damaged(tiff.read_unsigned_values(source, entry))?;
    Ok(match edges.as_deref() {
        Some(&[top, left, bottom, right]) => right.checked_sub(left).zip(bottom.checked_sub(top)),
        _ => None,
    })
}

fn read_image_size(source: &mut impl Source, tiff: Tiff, ifd: &Ifd) -> Result<Option<(u32, u32)>> {
    let width = tiff.first_unsigned_value(source, ifd, tag::IMAGE_WIDTH)?;
    let height = tiff.first_unsigned_value(source, ifd, tag::IMAGE_HEIGHT)?;
    Ok(width.zip(height))
}

fn scaled_by_default_scale(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
    (width, height): (u32, u32),
) -> Result<(u32, u32)> {
    let scales = none_if_damaged(tiff.read_rationals(source, ifd, tag::DEFAULT_SCALE))?;
    Ok(match scales.flatten().as_deref() {
        Some(&[across, down]) => (
            (f64::from(width) * across).round() as u32,
            (f64::from(height) * down).round() as u32,
        ),
        _ => (width, height),
    })
}

fn is_full_resolution_image(source: &mut impl Source, tiff: Tiff, ifd: &Ifd) -> Result<bool> {
    let subfile_type = tiff.first_unsigned_value(source, ifd, tag::NEW_SUBFILE_TYPE)?;
    Ok(subfile_type.unwrap_or(FULL_RESOLUTION_IMAGE) == FULL_RESOLUTION_IMAGE)
}

fn read_default_crop_size(
    source: &mut impl Source,
    tiff: Tiff,
    ifd: &Ifd,
) -> Result<Option<(u32, u32)>> {
    let Some(entry) = ifd.entry(tag::DEFAULT_CROP_SIZE) else {
        return Ok(None);
    };
    let whole_numbers = none_if_damaged(tiff.read_unsigned_values(source, entry))?;
    let values = match whole_numbers {
        Some(values) => values,
        None => tiff
            .read_rationals(source, ifd, tag::DEFAULT_CROP_SIZE)?
            .unwrap_or_default()
            .into_iter()
            .map(|ratio| ratio.round() as u32)
            .collect(),
    };
    Ok(match values[..] {
        [width, height] => Some((width, height)),
        _ => None,
    })
}

pub(super) fn largest_jpeg_size(previews: &[Preview]) -> Option<(u32, u32)> {
    previews
        .iter()
        .rfind(|preview| preview.format == PreviewFormat::Jpeg)
        .map(|preview| (preview.width, preview.height))
}

pub(super) fn plausible(size: Option<(u32, u32)>) -> Option<(u32, u32)> {
    size.filter(|&(width, height)| width > 0 && height > 0)
}
