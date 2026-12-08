use photorig_core::ShootingData;

use super::{Directories, ExifDirectory, tag};
use crate::Result;
use crate::tiff::{Ifd, Source, Tiff};

pub(super) fn read_shooting_data(
    source: &mut impl Source,
    directories: &Directories,
    lens: Option<String>,
) -> Result<ShootingData> {
    let Some(ExifDirectory {
        tiff,
        ifd: exif_ifd,
    }) = &directories.exif
    else {
        return Ok(ShootingData {
            lens,
            ..ShootingData::default()
        });
    };
    Ok(ShootingData {
        shutter_seconds: first_positive_ratio(source, *tiff, exif_ifd, tag::EXPOSURE_TIME)?,
        f_number: first_positive_ratio(source, *tiff, exif_ifd, tag::F_NUMBER)?,
        iso: read_iso(source, *tiff, exif_ifd)?,
        exposure_compensation_stops: read_exposure_compensation(source, *tiff, exif_ifd)?,
        focal_length_millimetres: first_positive_ratio(source, *tiff, exif_ifd, tag::FOCAL_LENGTH)?,
        lens,
    })
}

fn first_positive_ratio(
    source: &mut impl Source,
    tiff: Tiff,
    exif_ifd: &Ifd,
    tag: u16,
) -> Result<Option<f64>> {
    let ratios = tiff.read_rationals(source, exif_ifd, tag)?;
    Ok(ratios
        .and_then(|ratios| ratios.first().copied())
        .filter(|ratio| ratio.is_finite() && *ratio > 0.0))
}

fn read_iso(source: &mut impl Source, tiff: Tiff, exif_ifd: &Ifd) -> Result<Option<u32>> {
    let iso = tiff.first_unsigned_value(source, exif_ifd, tag::ISO)?;
    Ok(iso.filter(|iso| *iso > 0))
}

fn read_exposure_compensation(
    source: &mut impl Source,
    tiff: Tiff,
    exif_ifd: &Ifd,
) -> Result<Option<f64>> {
    let stops = tiff.read_signed_rationals(source, exif_ifd, tag::EXPOSURE_BIAS)?;
    Ok(stops
        .and_then(|stops| stops.first().copied())
        .filter(|stops| stops.is_finite()))
}
