use chrono::{NaiveDate, NaiveTime};
use photorig_core::GpsFix;

use super::{Directories, tag};
use crate::Result;
use crate::tiff::{Ifd, Source, Tiff, none_if_damaged};

const STATUS: u16 = 0x0009;
const LATITUDE_REF: u16 = 0x0001;
const LATITUDE: u16 = 0x0002;
const LONGITUDE_REF: u16 = 0x0003;
const LONGITUDE: u16 = 0x0004;
const ALTITUDE_REF: u16 = 0x0005;
const ALTITUDE: u16 = 0x0006;
const TIME_STAMP: u16 = 0x0007;
const DATE_STAMP: u16 = 0x001D;
const MEASUREMENT_VOID: &str = "V";
// CIPA DC-008: GPSAltitudeRef 1 is below sea level; "S" and "W" negate the coordinate.
const BELOW_SEA_LEVEL: u32 = 1;
const SOUTH_REFERENCE: &str = "S";
const WEST_REFERENCE: &str = "W";
const DEGREES_MINUTES_SECONDS: usize = 3;
const MINUTES_PER_DEGREE: f64 = 60.0;
const SECONDS_PER_DEGREE: f64 = 3600.0;
const NANOSECONDS_PER_SECOND: f64 = 1e9;
const LONGEST_LATITUDE_DEGREES: f64 = 90.0;
const LONGEST_LONGITUDE_DEGREES: f64 = 180.0;

pub(super) fn read_gps_fix(
    source: &mut impl Source,
    directories: &Directories,
) -> Result<Option<GpsFix>> {
    let tiff = directories.tiff;
    let Some(gps_offset) =
        tiff.first_unsigned_value(source, &directories.main_ifd, tag::GPS_IFD)?
    else {
        return Ok(None);
    };
    let Some(gps_ifd) = none_if_damaged(tiff.read_ifd(source, gps_offset))? else {
        return Ok(None);
    };
    read_fix(source, tiff, &gps_ifd)
}

fn read_fix(source: &mut impl Source, tiff: Tiff, gps_ifd: &Ifd) -> Result<Option<GpsFix>> {
    if tiff.read_text(source, gps_ifd, STATUS)?.as_deref() == Some(MEASUREMENT_VOID) {
        return Ok(None);
    }
    let latitude = read_coordinate(
        source,
        tiff,
        gps_ifd,
        LATITUDE_REF,
        LATITUDE,
        SOUTH_REFERENCE,
    )?;
    let longitude = read_coordinate(
        source,
        tiff,
        gps_ifd,
        LONGITUDE_REF,
        LONGITUDE,
        WEST_REFERENCE,
    )?;
    let (Some(latitude_degrees), Some(longitude_degrees)) = (latitude, longitude) else {
        return Ok(None);
    };
    if !is_on_earth(latitude_degrees, longitude_degrees) {
        return Ok(None);
    }
    Ok(Some(GpsFix {
        latitude_degrees,
        longitude_degrees,
        altitude_metres: read_altitude(source, tiff, gps_ifd)?,
        utc_date: read_utc_date(source, tiff, gps_ifd)?,
        utc_time: read_utc_time(source, tiff, gps_ifd)?,
    }))
}

fn is_on_earth(latitude_degrees: f64, longitude_degrees: f64) -> bool {
    latitude_degrees.abs() <= LONGEST_LATITUDE_DEGREES
        && longitude_degrees.abs() <= LONGEST_LONGITUDE_DEGREES
}

fn read_coordinate(
    source: &mut impl Source,
    tiff: Tiff,
    gps_ifd: &Ifd,
    reference_tag: u16,
    coordinate_tag: u16,
    negative_reference: &str,
) -> Result<Option<f64>> {
    let Some(parts) = tiff.read_rationals(source, gps_ifd, coordinate_tag)? else {
        return Ok(None);
    };
    let Some(degrees) = degrees_from_parts(&parts) else {
        return Ok(None);
    };
    let reference = tiff.read_text(source, gps_ifd, reference_tag)?;
    Ok(Some(
        match reference.as_deref() == Some(negative_reference) {
            true => -degrees,
            false => degrees,
        },
    ))
}

fn degrees_from_parts(parts: &[f64]) -> Option<f64> {
    let [degrees, minutes, seconds] = parts.get(..DEGREES_MINUTES_SECONDS)?.try_into().ok()?;
    let total = degrees + minutes / MINUTES_PER_DEGREE + seconds / SECONDS_PER_DEGREE;
    total.is_finite().then_some(total)
}

fn read_altitude(source: &mut impl Source, tiff: Tiff, gps_ifd: &Ifd) -> Result<Option<f64>> {
    let altitude = tiff
        .read_rationals(source, gps_ifd, ALTITUDE)?
        .and_then(|values| values.first().copied())
        .filter(|metres| metres.is_finite());
    let below_sea_level =
        tiff.first_unsigned_value(source, gps_ifd, ALTITUDE_REF)? == Some(BELOW_SEA_LEVEL);
    Ok(altitude.map(|metres| match below_sea_level {
        true => -metres,
        false => metres,
    }))
}

fn read_utc_time(source: &mut impl Source, tiff: Tiff, gps_ifd: &Ifd) -> Result<Option<NaiveTime>> {
    let parts = tiff.read_rationals(source, gps_ifd, TIME_STAMP)?;
    Ok(parts.and_then(|parts| time_of_day_from_parts(&parts)))
}

fn time_of_day_from_parts(parts: &[f64]) -> Option<NaiveTime> {
    let [hours, minutes, seconds] = parts.get(..DEGREES_MINUTES_SECONDS)?.try_into().ok()?;
    let whole_seconds = seconds.floor();
    let nanoseconds = ((seconds - whole_seconds) * NANOSECONDS_PER_SECOND).round();
    NaiveTime::from_hms_nano_opt(
        whole_number(hours)?,
        whole_number(minutes)?,
        whole_number(whole_seconds)?,
        whole_number(nanoseconds)?,
    )
}

fn whole_number(value: f64) -> Option<u32> {
    (value.is_finite() && value >= 0.0 && value <= f64::from(u32::MAX)).then_some(value as u32)
}

fn read_utc_date(source: &mut impl Source, tiff: Tiff, gps_ifd: &Ifd) -> Result<Option<NaiveDate>> {
    let stamp = tiff.read_text(source, gps_ifd, DATE_STAMP)?;
    Ok(stamp.and_then(|stamp| NaiveDate::parse_from_str(&stamp, "%Y:%m:%d").ok()))
}
