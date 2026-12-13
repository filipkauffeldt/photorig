use chrono::{Datelike, NaiveDateTime, Timelike};
use photorig_core::{CameraInfo, GpsFix, ShootingData};

pub(crate) const EXIF_APP1_SIGNATURE: &[u8] = b"Exif\x00\x00";
// TIFF 6.0 §2: magic 42, 8-byte header, 12-byte entries, 4-byte inline values, next-IFD offset.
const TIFF_MAGIC: u16 = 42;
const TIFF_HEADER_BYTES: u32 = 8;
const ENTRY_BYTES: usize = 12;
const INLINE_VALUE_BYTES: usize = 4;
const UPRIGHT_ORIENTATION: u16 = 1;
const Y_CB_CR_POSITIONING_CENTERED: u16 = 1;
// CIPA DC-008: ExifVersion 2.31, YCbCr components, sRGB/uncalibrated, R03 Adobe RGB, version 1.00, ISO speed, GPS 2.3.0.0.
const EXIF_VERSION: &[u8] = b"0231";
const COMPONENTS_CONFIGURATION_Y_CB_CR: [u8; 4] = [1, 2, 3, 0];
const SRGB_COLOR_SPACE: u16 = 1;
const UNCALIBRATED_COLOR_SPACE: u16 = 0xFFFF;
const OPTION_FILE_INDEX: &str = "R03";
const INTEROPERABILITY_VERSION: &[u8] = b"0100";
const ISO_SPEED_SENSITIVITY_TYPE: u16 = 3;
const LONGEST_SENSITIVITY_IN_ONE_SHORT: u32 = u16::MAX as u32;
const GPS_VERSION: [u8; 4] = [2, 3, 0, 0];
const MICROARCSECONDS_PER_DEGREE: u64 = 3_600_000_000;
const MICROARCSECONDS_PER_MINUTE: u64 = 60_000_000;
const MICROARCSECONDS_PER_SECOND: u32 = 1_000_000;
const MILLISECONDS_PER_SECOND: u32 = 1000;
const NANOSECONDS_PER_SECOND: u32 = 1_000_000_000;
const NANOSECONDS_PER_MILLISECOND: u32 = 1_000_000;
const CONTINUED_FRACTION_TERMS: usize = 40;
const RATIO_TOLERANCE: f64 = 1e-9;

// TIFF 6.0 field types; EXIF (CIPA DC-008) uses the same encoding.
mod field_type {
    pub(super) const BYTE: u16 = 1;
    pub(super) const ASCII: u16 = 2;
    pub(super) const SHORT: u16 = 3;
    pub(super) const LONG: u16 = 4;
    pub(super) const RATIONAL: u16 = 5;
    pub(super) const UNDEFINED: u16 = 7;
    pub(super) const SIGNED_RATIONAL: u16 = 10;
}

const ENTRY_COUNT_BYTES: usize = 2;
const NEXT_IFD_OFFSET_BYTES: usize = 4;
const NO_NEXT_IFD: u32 = 0;

// Baseline tags per TIFF 6.0; the EXIF, GPS and interoperability tags are per CIPA DC-008.
mod tag {
    pub(super) const MAKE: u16 = 0x010F;
    pub(super) const MODEL: u16 = 0x0110;
    pub(super) const ORIENTATION: u16 = 0x0112;
    pub(super) const SOFTWARE: u16 = 0x0131;
    pub(super) const Y_CB_CR_POSITIONING: u16 = 0x0213;
    pub(super) const EXIF_IFD: u16 = 0x8769;
    pub(super) const GPS_IFD: u16 = 0x8825;
    pub(super) const INTEROPERABILITY_IFD: u16 = 0xA005;
    pub(super) const INTEROPERABILITY_INDEX: u16 = 0x0001;
    pub(super) const INTEROPERABILITY_VERSION: u16 = 0x0002;
    pub(super) const EXPOSURE_TIME: u16 = 0x829A;
    pub(super) const F_NUMBER: u16 = 0x829D;
    pub(super) const ISO: u16 = 0x8827;
    pub(super) const SENSITIVITY_TYPE: u16 = 0x8830;
    pub(super) const ISO_SPEED: u16 = 0x8833;
    pub(super) const EXIF_VERSION: u16 = 0x9000;
    pub(super) const DATE_TIME_ORIGINAL: u16 = 0x9003;
    pub(super) const COMPONENTS_CONFIGURATION: u16 = 0x9101;
    pub(super) const OFFSET_TIME_ORIGINAL: u16 = 0x9011;
    pub(super) const EXPOSURE_BIAS: u16 = 0x9204;
    pub(super) const FOCAL_LENGTH: u16 = 0x920A;
    pub(super) const SUBSEC_TIME_ORIGINAL: u16 = 0x9291;
    pub(super) const COLOR_SPACE: u16 = 0xA001;
    pub(super) const PIXEL_X_DIMENSION: u16 = 0xA002;
    pub(super) const PIXEL_Y_DIMENSION: u16 = 0xA003;
    pub(super) const BODY_SERIAL: u16 = 0xA431;
    pub(super) const LENS_MODEL: u16 = 0xA434;
    pub(super) const GPS_VERSION_ID: u16 = 0x0000;
    pub(super) const GPS_LATITUDE_REF: u16 = 0x0001;
    pub(super) const GPS_LATITUDE: u16 = 0x0002;
    pub(super) const GPS_LONGITUDE_REF: u16 = 0x0003;
    pub(super) const GPS_LONGITUDE: u16 = 0x0004;
    pub(super) const GPS_ALTITUDE_REF: u16 = 0x0005;
    pub(super) const GPS_ALTITUDE: u16 = 0x0006;
    pub(super) const GPS_TIME_STAMP: u16 = 0x0007;
    pub(super) const GPS_DATE_STAMP: u16 = 0x001D;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExifColorSpace {
    Srgb,
    Uncalibrated,
    AdobeRgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExifByteOrder {
    LittleEndian,
    BigEndian,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExifFacts {
    pub camera_make: Option<String>,
    pub camera: CameraInfo,
    pub software: Option<String>,
    pub capture_time: Option<NaiveDateTime>,
    pub capture_offset: Option<String>,
    pub shooting: ShootingData,
    pub pixel_size: (u32, u32),
    pub color_space: ExifColorSpace,
    pub gps: Option<GpsFix>,
}

pub fn encode_exif_tiff(facts: &ExifFacts, byte_order: ExifByteOrder) -> Vec<u8> {
    let has_gps = facts.gps.is_some();
    let has_interoperability = facts.color_space == ExifColorSpace::AdobeRgb;
    let main_length = ifd_block_length(
        &main_ifd_entries(facts, 0, has_gps.then_some(0)),
        byte_order,
    );
    let exif_length = ifd_block_length(
        &exif_ifd_entries(facts, has_interoperability.then_some(0)),
        byte_order,
    );
    let exif_start = TIFF_HEADER_BYTES + main_length;
    let after_exif = exif_start + exif_length;
    let interoperability_start = has_interoperability.then_some(after_exif);
    let interoperability_length = match has_interoperability {
        true => ifd_block_length(&interoperability_ifd_entries(), byte_order),
        false => 0,
    };
    let gps_start = has_gps.then_some(after_exif + interoperability_length);
    let mut tiff = tiff_header(byte_order);
    let main_entries = main_ifd_entries(facts, exif_start, gps_start);
    tiff.extend(ifd_block(&main_entries, TIFF_HEADER_BYTES, byte_order));
    let exif_entries = exif_ifd_entries(facts, interoperability_start);
    tiff.extend(ifd_block(&exif_entries, exif_start, byte_order));
    if let Some(start) = interoperability_start {
        tiff.extend(ifd_block(
            &interoperability_ifd_entries(),
            start,
            byte_order,
        ));
    }
    if let (Some(entries), Some(start)) = (gps_ifd_entries(facts), gps_start) {
        tiff.extend(ifd_block(&entries, start, byte_order));
    }
    tiff
}

fn tiff_header(byte_order: ExifByteOrder) -> Vec<u8> {
    let mut header = match byte_order {
        ExifByteOrder::LittleEndian => b"II".to_vec(),
        ExifByteOrder::BigEndian => b"MM".to_vec(),
    };
    header.extend(byte_order.u16_bytes(TIFF_MAGIC));
    header.extend(byte_order.u32_bytes(TIFF_HEADER_BYTES));
    header
}

#[derive(Debug, Clone)]
struct Entry {
    tag: u16,
    value: Value,
}

#[derive(Debug, Clone)]
enum Value {
    Ascii(String),
    Byte(Vec<u8>),
    Short(u16),
    Long(u32),
    Rational(Vec<(u32, u32)>),
    SignedRational(i32, i32),
    Undefined(Vec<u8>),
}

fn entry(tag: u16, value: Value) -> Entry {
    Entry { tag, value }
}

fn main_ifd_entries(facts: &ExifFacts, exif_start: u32, gps_start: Option<u32>) -> Vec<Entry> {
    let mut entries = vec![
        entry(tag::ORIENTATION, Value::Short(UPRIGHT_ORIENTATION)),
        entry(
            tag::Y_CB_CR_POSITIONING,
            Value::Short(Y_CB_CR_POSITIONING_CENTERED),
        ),
        entry(tag::EXIF_IFD, Value::Long(exif_start)),
    ];
    if let Some(gps_start) = gps_start {
        entries.push(entry(tag::GPS_IFD, Value::Long(gps_start)));
    }
    push_text(&mut entries, tag::MAKE, facts.camera_make.as_deref());
    push_text(&mut entries, tag::MODEL, facts.camera.model.as_deref());
    push_text(&mut entries, tag::SOFTWARE, facts.software.as_deref());
    entries
}

fn exif_ifd_entries(facts: &ExifFacts, interoperability_start: Option<u32>) -> Vec<Entry> {
    let mut entries = vec![
        entry(tag::EXIF_VERSION, Value::Undefined(EXIF_VERSION.to_vec())),
        entry(
            tag::COMPONENTS_CONFIGURATION,
            Value::Undefined(COMPONENTS_CONFIGURATION_Y_CB_CR.to_vec()),
        ),
        entry(tag::COLOR_SPACE, Value::Short(color_space_code(facts))),
        entry(tag::PIXEL_X_DIMENSION, Value::Long(facts.pixel_size.0)),
        entry(tag::PIXEL_Y_DIMENSION, Value::Long(facts.pixel_size.1)),
    ];
    if let Some(start) = interoperability_start {
        entries.push(entry(tag::INTEROPERABILITY_IFD, Value::Long(start)));
    }
    push_capture_time(&mut entries, facts);
    push_exposure(&mut entries, &facts.shooting);
    push_text(
        &mut entries,
        tag::LENS_MODEL,
        facts.shooting.lens.as_deref(),
    );
    push_text(
        &mut entries,
        tag::BODY_SERIAL,
        facts.camera.serial.as_deref(),
    );
    entries
}

fn interoperability_ifd_entries() -> Vec<Entry> {
    vec![
        entry(
            tag::INTEROPERABILITY_INDEX,
            Value::Ascii(OPTION_FILE_INDEX.to_owned()),
        ),
        entry(
            tag::INTEROPERABILITY_VERSION,
            Value::Undefined(INTEROPERABILITY_VERSION.to_vec()),
        ),
    ]
}

fn color_space_code(facts: &ExifFacts) -> u16 {
    match facts.color_space {
        ExifColorSpace::Srgb => SRGB_COLOR_SPACE,
        ExifColorSpace::Uncalibrated | ExifColorSpace::AdobeRgb => UNCALIBRATED_COLOR_SPACE,
    }
}

fn push_text(entries: &mut Vec<Entry>, tag: u16, text: Option<&str>) {
    let printable: Option<String> = text
        .map(|text| {
            text.chars()
                .filter(|character| *character != '\0')
                .collect()
        })
        .filter(|text: &String| !text.trim().is_empty());
    if let Some(printable) = printable {
        entries.push(entry(tag, Value::Ascii(printable)));
    }
}

fn push_capture_time(entries: &mut Vec<Entry>, facts: &ExifFacts) {
    let Some(capture_time) = facts.capture_time else {
        return;
    };
    entries.push(entry(
        tag::DATE_TIME_ORIGINAL,
        Value::Ascii(capture_time.format("%Y:%m:%d %H:%M:%S").to_string()),
    ));
    if let Some(subseconds) = subsecond_digits(capture_time) {
        entries.push(entry(tag::SUBSEC_TIME_ORIGINAL, Value::Ascii(subseconds)));
    }
    push_text(
        entries,
        tag::OFFSET_TIME_ORIGINAL,
        facts.capture_offset.as_deref(),
    );
}

fn subsecond_digits(capture_time: NaiveDateTime) -> Option<String> {
    let digits = format!("{:09}", capture_time.nanosecond() % NANOSECONDS_PER_SECOND);
    let significant = digits.trim_end_matches('0');
    (!significant.is_empty()).then(|| significant.to_owned())
}

fn push_exposure(entries: &mut Vec<Entry>, shooting: &ShootingData) {
    push_ratio(entries, tag::EXPOSURE_TIME, shooting.shutter_seconds);
    push_ratio(entries, tag::F_NUMBER, shooting.f_number);
    push_ratio(
        entries,
        tag::FOCAL_LENGTH,
        shooting.focal_length_millimetres,
    );
    if let Some(stops) = shooting.exposure_compensation_stops.and_then(signed_ratio) {
        entries.push(entry(
            tag::EXPOSURE_BIAS,
            Value::SignedRational(stops.0, stops.1),
        ));
    }
    push_sensitivity(entries, shooting.iso);
}

fn push_ratio(entries: &mut Vec<Entry>, tag: u16, value: Option<f64>) {
    if let Some(ratio) = value.and_then(unsigned_ratio) {
        entries.push(entry(tag, Value::Rational(vec![ratio])));
    }
}

fn push_sensitivity(entries: &mut Vec<Entry>, iso: Option<u32>) {
    let Some(iso) = iso.filter(|iso| *iso > 0) else {
        return;
    };
    let short = iso.min(LONGEST_SENSITIVITY_IN_ONE_SHORT) as u16;
    entries.push(entry(tag::ISO, Value::Short(short)));
    if iso > LONGEST_SENSITIVITY_IN_ONE_SHORT {
        entries.push(entry(
            tag::SENSITIVITY_TYPE,
            Value::Short(ISO_SPEED_SENSITIVITY_TYPE),
        ));
        entries.push(entry(tag::ISO_SPEED, Value::Long(iso)));
    }
}

fn gps_ifd_entries(facts: &ExifFacts) -> Option<Vec<Entry>> {
    let fix = facts.gps?;
    let mut entries = vec![
        entry(tag::GPS_VERSION_ID, Value::Byte(GPS_VERSION.to_vec())),
        entry(
            tag::GPS_LATITUDE_REF,
            Value::Ascii(hemisphere(fix.latitude_degrees, "N", "S")),
        ),
        entry(
            tag::GPS_LATITUDE,
            Value::Rational(degrees_minutes_seconds(fix.latitude_degrees)),
        ),
        entry(
            tag::GPS_LONGITUDE_REF,
            Value::Ascii(hemisphere(fix.longitude_degrees, "E", "W")),
        ),
        entry(
            tag::GPS_LONGITUDE,
            Value::Rational(degrees_minutes_seconds(fix.longitude_degrees)),
        ),
    ];
    push_altitude(&mut entries, fix.altitude_metres);
    if let Some(time) = fix.utc_time {
        entries.push(entry(
            tag::GPS_TIME_STAMP,
            Value::Rational(time_of_day_ratios(time)),
        ));
    }
    if let Some(date) = fix.utc_date {
        let stamp = format!("{:04}:{:02}:{:02}", date.year(), date.month(), date.day());
        entries.push(entry(tag::GPS_DATE_STAMP, Value::Ascii(stamp)));
    }
    Some(entries)
}

fn hemisphere(degrees: f64, positive: &str, negative: &str) -> String {
    match degrees < 0.0 {
        true => negative.to_owned(),
        false => positive.to_owned(),
    }
}

pub(crate) fn degrees_minutes_seconds(signed_degrees: f64) -> Vec<(u32, u32)> {
    let total = (signed_degrees.abs() * MICROARCSECONDS_PER_DEGREE as f64).round() as u64;
    let degrees = total / MICROARCSECONDS_PER_DEGREE;
    let after_degrees = total % MICROARCSECONDS_PER_DEGREE;
    let minutes = after_degrees / MICROARCSECONDS_PER_MINUTE;
    let seconds = after_degrees % MICROARCSECONDS_PER_MINUTE;
    vec![
        (degrees as u32, 1),
        (minutes as u32, 1),
        (seconds as u32, MICROARCSECONDS_PER_SECOND),
    ]
}

fn push_altitude(entries: &mut Vec<Entry>, altitude_metres: Option<f64>) {
    let Some(altitude) = altitude_metres.filter(|metres| metres.is_finite()) else {
        return;
    };
    let Some(ratio) = altitude_ratio(altitude.abs()) else {
        return;
    };
    entries.push(entry(
        tag::GPS_ALTITUDE_REF,
        Value::Byte(vec![u8::from(altitude < 0.0)]),
    ));
    entries.push(entry(tag::GPS_ALTITUDE, Value::Rational(vec![ratio])));
}

fn altitude_ratio(metres_from_sea_level: f64) -> Option<(u32, u32)> {
    match metres_from_sea_level == 0.0 {
        true => Some((0, 1)),
        false => unsigned_ratio(metres_from_sea_level),
    }
}

fn time_of_day_ratios(time: chrono::NaiveTime) -> Vec<(u32, u32)> {
    let milliseconds = time.second() * MILLISECONDS_PER_SECOND
        + time.nanosecond() % NANOSECONDS_PER_SECOND / NANOSECONDS_PER_MILLISECOND;
    vec![
        (time.hour(), 1),
        (time.minute(), 1),
        (milliseconds, MILLISECONDS_PER_SECOND),
    ]
}

pub(crate) fn unsigned_ratio(value: f64) -> Option<(u32, u32)> {
    let representable = value.is_finite() && value > 0.0 && value <= f64::from(u32::MAX);
    representable.then(|| closest_ratio(value))
}

pub(crate) fn signed_ratio(value: f64) -> Option<(i32, i32)> {
    if !value.is_finite() || value.abs() > f64::from(i32::MAX) {
        return None;
    }
    if value == 0.0 {
        return Some((0, 1));
    }
    let (numerator, denominator) = closest_ratio(value.abs());
    let signed_numerator = i32::try_from(numerator).ok()?;
    let denominator = i32::try_from(denominator).ok()?;
    Some((signed_numerator * value.signum() as i32, denominator))
}

pub(crate) fn closest_ratio(value: f64) -> (u32, u32) {
    let mut remainder = value;
    let (mut previous_numerator, mut numerator) = (0u64, 1u64);
    let (mut previous_denominator, mut denominator) = (1u64, 0u64);
    for _ in 0..CONTINUED_FRACTION_TERMS {
        let term = remainder.floor();
        let next_numerator = term as u64 * numerator + previous_numerator;
        let next_denominator = term as u64 * denominator + previous_denominator;
        if next_numerator > u64::from(u32::MAX) || next_denominator > u64::from(u32::MAX) {
            break;
        }
        (previous_numerator, numerator) = (numerator, next_numerator);
        (previous_denominator, denominator) = (denominator, next_denominator);
        let fraction = remainder - term;
        let approximation = numerator as f64 / denominator as f64;
        if fraction == 0.0 || (approximation - value).abs() <= value * RATIO_TOLERANCE {
            break;
        }
        remainder = fraction.recip();
    }
    (numerator as u32, denominator as u32)
}

impl ExifByteOrder {
    fn u16_bytes(self, value: u16) -> [u8; 2] {
        match self {
            Self::LittleEndian => value.to_le_bytes(),
            Self::BigEndian => value.to_be_bytes(),
        }
    }

    fn u32_bytes(self, value: u32) -> [u8; 4] {
        match self {
            Self::LittleEndian => value.to_le_bytes(),
            Self::BigEndian => value.to_be_bytes(),
        }
    }
}

struct EncodedValue {
    type_code: u16,
    count: u32,
    bytes: Vec<u8>,
}

fn encode_value(value: &Value, byte_order: ExifByteOrder) -> EncodedValue {
    match value {
        Value::Ascii(text) => {
            let mut bytes = text.as_bytes().to_vec();
            bytes.push(0);
            EncodedValue {
                type_code: field_type::ASCII,
                count: bytes.len() as u32,
                bytes,
            }
        }
        Value::Byte(bytes) => EncodedValue {
            type_code: field_type::BYTE,
            count: bytes.len() as u32,
            bytes: bytes.clone(),
        },
        Value::Short(number) => EncodedValue {
            type_code: field_type::SHORT,
            count: 1,
            bytes: byte_order.u16_bytes(*number).to_vec(),
        },
        Value::Long(number) => EncodedValue {
            type_code: field_type::LONG,
            count: 1,
            bytes: byte_order.u32_bytes(*number).to_vec(),
        },
        Value::Rational(ratios) => EncodedValue {
            type_code: field_type::RATIONAL,
            count: ratios.len() as u32,
            bytes: ratios
                .iter()
                .flat_map(|(numerator, denominator)| {
                    [
                        byte_order.u32_bytes(*numerator),
                        byte_order.u32_bytes(*denominator),
                    ]
                    .concat()
                })
                .collect(),
        },
        Value::SignedRational(numerator, denominator) => EncodedValue {
            type_code: field_type::SIGNED_RATIONAL,
            count: 1,
            bytes: [
                byte_order.u32_bytes(*numerator as u32),
                byte_order.u32_bytes(*denominator as u32),
            ]
            .concat(),
        },
        Value::Undefined(bytes) => EncodedValue {
            type_code: field_type::UNDEFINED,
            count: bytes.len() as u32,
            bytes: bytes.clone(),
        },
    }
}

fn ifd_block_length(entries: &[Entry], byte_order: ExifByteOrder) -> u32 {
    ifd_block(entries, 0, byte_order).len() as u32
}

fn ifd_block(entries: &[Entry], block_start: u32, byte_order: ExifByteOrder) -> Vec<u8> {
    let mut ordered: Vec<&Entry> = entries.iter().collect();
    ordered.sort_by_key(|entry| entry.tag);
    let table_bytes = ENTRY_COUNT_BYTES + ordered.len() * ENTRY_BYTES + NEXT_IFD_OFFSET_BYTES;
    let mut table = byte_order.u16_bytes(ordered.len() as u16).to_vec();
    let mut data: Vec<u8> = Vec::new();
    for entry in ordered {
        let encoded = encode_value(&entry.value, byte_order);
        table.extend(byte_order.u16_bytes(entry.tag));
        table.extend(byte_order.u16_bytes(encoded.type_code));
        table.extend(byte_order.u32_bytes(encoded.count));
        match encoded.bytes.len() <= INLINE_VALUE_BYTES {
            true => {
                table.extend(&encoded.bytes);
                table.extend(std::iter::repeat_n(
                    0,
                    INLINE_VALUE_BYTES - encoded.bytes.len(),
                ));
            }
            false => {
                let offset = block_start + (table_bytes + data.len()) as u32;
                table.extend(byte_order.u32_bytes(offset));
                data.extend(&encoded.bytes);
                if data.len() % 2 == 1 {
                    data.push(0);
                }
            }
        }
    }
    table.extend(byte_order.u32_bytes(NO_NEXT_IFD));
    debug_assert_eq!(table.len(), table_bytes);
    table.extend(data);
    table
}
