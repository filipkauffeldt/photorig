use photorig_core::MetadataFields;

use crate::error::{MetaError, Result};
use crate::fields::{self, FieldName, FieldValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IimKind {
    Scalar,
    List,
    DateCreated,
}

const FIELD_IIM_DATASETS: [(FieldName, u8, IimKind); 21] = [
    (FieldName::Title, OBJECT_NAME, IimKind::Scalar),
    (FieldName::Urgency, URGENCY, IimKind::Scalar),
    (FieldName::Category, CATEGORY, IimKind::Scalar),
    (
        FieldName::SupplementalCategories,
        SUPPLEMENTAL_CATEGORIES,
        IimKind::List,
    ),
    (FieldName::Keywords, KEYWORDS, IimKind::List),
    (
        FieldName::Instructions,
        SPECIAL_INSTRUCTIONS,
        IimKind::Scalar,
    ),
    (FieldName::Creator, BY_LINE, IimKind::Scalar),
    (FieldName::CreatorJobTitle, BY_LINE_TITLE, IimKind::Scalar),
    (FieldName::City, CITY, IimKind::Scalar),
    (FieldName::Sublocation, SUB_LOCATION, IimKind::Scalar),
    (FieldName::ProvinceState, PROVINCE_STATE, IimKind::Scalar),
    (FieldName::CountryCode, COUNTRY_CODE, IimKind::Scalar),
    (FieldName::Country, COUNTRY, IimKind::Scalar),
    (FieldName::JobId, TRANSMISSION_REFERENCE, IimKind::Scalar),
    (FieldName::Headline, HEADLINE, IimKind::Scalar),
    (FieldName::CreditLine, CREDIT, IimKind::Scalar),
    (FieldName::Source, SOURCE, IimKind::Scalar),
    (
        FieldName::CopyrightNotice,
        COPYRIGHT_NOTICE,
        IimKind::Scalar,
    ),
    (FieldName::Description, CAPTION, IimKind::Scalar),
    (FieldName::DescriptionWriter, WRITER_EDITOR, IimKind::Scalar),
    (FieldName::DateCreated, DATE_CREATED, IimKind::DateCreated),
];

// IIM: 1:90 UTF-8 marker ESC %G (ISO/IEC 2022); record 1 envelope, record 2 application datasets.
pub const UTF8_MARKER: &[u8] = b"\x1b%G";
const RECORD_VERSION: &[u8] = &[0x00, 0x04];
const UTF8_CODED_CHARACTER_SET: (u8, u8) = (1, 90);
const APPLICATION_RECORD: u8 = 2;
const RECORD_VERSION_DATASET: u8 = 0;
const OBJECT_NAME: u8 = 5;
const URGENCY: u8 = 10;
const CATEGORY: u8 = 15;
const SUPPLEMENTAL_CATEGORIES: u8 = 20;
const KEYWORDS: u8 = 25;
const SPECIAL_INSTRUCTIONS: u8 = 40;
const DATE_CREATED: u8 = 55;
const TIME_CREATED: u8 = 60;
const BY_LINE: u8 = 80;
const BY_LINE_TITLE: u8 = 85;
const CITY: u8 = 90;
const SUB_LOCATION: u8 = 92;
const PROVINCE_STATE: u8 = 95;
const COUNTRY_CODE: u8 = 100;
const COUNTRY: u8 = 101;
const TRANSMISSION_REFERENCE: u8 = 103;
const HEADLINE: u8 = 105;
const CREDIT: u8 = 110;
const SOURCE: u8 = 115;
const COPYRIGHT_NOTICE: u8 = 116;
const CAPTION: u8 = 120;
const WRITER_EDITOR: u8 = 122;
// IIM 2:55 stores CCYYMMDD; 2:60 stores HHMMSS, optionally with a ±HHMM zone.
const IIM_DATE_DIGITS: usize = 8;
const IIM_TIME_DIGITS: usize = 6;
const IIM_ZONE_DIGITS: usize = 4;
const ISO_DATE_LENGTH: usize = 10;
// IIM dataset: 0x1C marker, record, dataset, then a 2-byte length or 0x8000 and a 4-byte length.
const DATASET_MARKER: u8 = 0x1c;
const DATASET_HEADER_BYTES: usize = 3;
const RECORD_NUMBER_OFFSET: usize = 1;
const DATASET_NUMBER_OFFSET: usize = 2;
const EXTENDED_LENGTH_TAG: u16 = 0x8000;
const SHORT_LENGTH_BYTES: usize = 2;
const EXTENDED_LENGTH_BYTES: usize = 4;

pub const PHOTOSHOP_SIGNATURE: &[u8] = b"Photoshop 3.0\x00";
// Adobe Photoshop file formats: 8BIM resources with even-padded names and data.
const IRB_SIGNATURE: &[u8] = b"8BIM";
const IPTC_RESOURCE_ID: u16 = 0x0404;
const RESOURCE_ID_BYTES: usize = 2;
const RESOURCE_SIZE_BYTES: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageResource {
    pub id: u16,
    pub name: Vec<u8>,
    pub data: Vec<u8>,
}

pub fn encode_iim(fields: &MetadataFields) -> Result<Vec<u8>> {
    let mut datasets = header_datasets();
    push_field_datasets(&mut datasets, fields)?;
    finish_block(datasets)
}

pub fn encode_iim_merged(fields: &MetadataFields, existing_block: &[u8]) -> Result<Vec<u8>> {
    let existing = match reusable_datasets(existing_block) {
        Some(existing) => existing,
        None => return encode_iim(fields),
    };
    let current = decode_iim(existing_block)?;
    let mut datasets = header_datasets();
    let mut touched: Vec<(u8, u8)> = vec![
        UTF8_CODED_CHARACTER_SET,
        (APPLICATION_RECORD, RECORD_VERSION_DATASET),
    ];
    for (field, dataset_number, kind) in FIELD_IIM_DATASETS {
        if fields::value(fields, field) == fields::value(&current, field) {
            continue;
        }
        let dataset = (APPLICATION_RECORD, dataset_number);
        touched.push(dataset);
        if kind == IimKind::DateCreated {
            touched.push((APPLICATION_RECORD, TIME_CREATED));
        }
    }
    push_changed_field_datasets(&mut datasets, fields, &touched)?;
    for (record, dataset, data) in existing {
        if touched.contains(&(record, dataset)) {
            continue;
        }
        datasets.push((record, dataset, data));
    }
    finish_block(datasets)
}

fn reusable_datasets(existing_block: &[u8]) -> Option<Vec<(u8, u8, Vec<u8>)>> {
    if existing_block.is_empty() {
        return None;
    }
    let datasets = parse_datasets(existing_block).ok()?;
    let is_utf8 = datasets.iter().any(|(record, dataset, data)| {
        (*record, *dataset) == UTF8_CODED_CHARACTER_SET && data == UTF8_MARKER
    });
    is_utf8.then_some(datasets)
}

fn header_datasets() -> Vec<(u8, u8, Vec<u8>)> {
    vec![
        (
            UTF8_CODED_CHARACTER_SET.0,
            UTF8_CODED_CHARACTER_SET.1,
            UTF8_MARKER.to_vec(),
        ),
        (
            APPLICATION_RECORD,
            RECORD_VERSION_DATASET,
            RECORD_VERSION.to_vec(),
        ),
    ]
}

fn push_field_datasets(
    datasets: &mut Vec<(u8, u8, Vec<u8>)>,
    fields: &MetadataFields,
) -> Result<()> {
    for (field, dataset_number, kind) in FIELD_IIM_DATASETS {
        let dataset = (APPLICATION_RECORD, dataset_number);
        push_one_field_datasets(datasets, fields, field, dataset, kind)?;
    }
    Ok(())
}

fn push_changed_field_datasets(
    datasets: &mut Vec<(u8, u8, Vec<u8>)>,
    fields: &MetadataFields,
    touched: &[(u8, u8)],
) -> Result<()> {
    for (field, dataset_number, kind) in FIELD_IIM_DATASETS {
        let dataset = (APPLICATION_RECORD, dataset_number);
        if !touched.contains(&dataset) {
            continue;
        }
        push_one_field_datasets(datasets, fields, field, dataset, kind)?;
    }
    Ok(())
}

fn push_one_field_datasets(
    datasets: &mut Vec<(u8, u8, Vec<u8>)>,
    fields: &MetadataFields,
    field: FieldName,
    dataset: (u8, u8),
    kind: IimKind,
) -> Result<()> {
    match kind {
        IimKind::Scalar => {
            if let Some(FieldValue::Text(text)) = fields::value(fields, field) {
                if !text.trim().is_empty() {
                    datasets.push((dataset.0, dataset.1, text.into_bytes()));
                }
            } else if let Some(FieldValue::Number(number)) = fields::value(fields, field) {
                datasets.push((dataset.0, dataset.1, number.to_string().into_bytes()));
            }
        }
        IimKind::List => {
            if let Some(FieldValue::List(items)) = fields::value(fields, field) {
                for item in items {
                    datasets.push((dataset.0, dataset.1, item.into_bytes()));
                }
            }
        }
        IimKind::DateCreated => {
            if let Some(FieldValue::Text(date_created)) = fields::value(fields, field) {
                let (date, time) = split_date_created(&date_created)?;
                datasets.push((APPLICATION_RECORD, DATE_CREATED, date.into_bytes()));
                if let Some(time) = time {
                    datasets.push((APPLICATION_RECORD, TIME_CREATED, time.into_bytes()));
                }
            }
        }
    }
    Ok(())
}

fn finish_block(mut datasets: Vec<(u8, u8, Vec<u8>)>) -> Result<Vec<u8>> {
    datasets.sort_by_key(|(record, dataset, _)| (*record, *dataset));
    let mut block = Vec::new();
    for (record, dataset, data) in datasets {
        push_dataset(&mut block, record, dataset, &data);
    }
    Ok(block)
}

pub fn split_date_created(value: &str) -> Result<(String, Option<String>)> {
    let invalid = || MetaError::InvalidDateCreated {
        text: value.to_owned(),
    };
    if value.len() < ISO_DATE_LENGTH {
        return Err(invalid());
    }
    let bytes = value.as_bytes();
    if !bytes[..4].iter().all(u8::is_ascii_digit)
        || bytes[4] != b'-'
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || bytes[7] != b'-'
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return Err(invalid());
    }
    let date = format!("{}{}{}", &value[0..4], &value[5..7], &value[8..10]);
    let rest = &value[ISO_DATE_LENGTH..];
    if rest.is_empty() {
        return Ok((date, None));
    }
    let Some(time) = rest.strip_prefix('T') else {
        return Err(invalid());
    };
    if time.len() < 5
        || !time[..2].bytes().all(|byte| byte.is_ascii_digit())
        || time.as_bytes()[2] != b':'
        || !time[3..5].bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(invalid());
    }
    let second = match time.get(6..8) {
        Some(second) if time.as_bytes()[5] == b':' => second.to_owned(),
        _ => "00".to_owned(),
    };
    let after_seconds = &time[8.min(time.len())..];
    let zone = after_seconds
        .find(['+', '-', 'Z'])
        .map(|index| &after_seconds[index..]);
    let zone = match zone {
        None => String::new(),
        Some("Z") => "+0000".to_owned(),
        Some(zone) => zone.replace(':', ""),
    };
    Ok((
        date,
        Some(format!("{}{}{second}{zone}", &time[0..2], &time[3..5])),
    ))
}

fn push_dataset(block: &mut Vec<u8>, record: u8, dataset: u8, data: &[u8]) {
    block.push(DATASET_MARKER);
    block.push(record);
    block.push(dataset);
    let length = data.len();
    if length < usize::from(EXTENDED_LENGTH_TAG) {
        block.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        block.extend_from_slice(&EXTENDED_LENGTH_TAG.to_be_bytes());
        block.extend_from_slice(&(length as u32).to_be_bytes());
    }
    block.extend_from_slice(data);
}

pub fn decode_iim(block: &[u8]) -> Result<MetadataFields> {
    let datasets = parse_datasets(block)?;
    let is_utf8 = datasets.iter().any(|(record, dataset, data)| {
        *record == UTF8_CODED_CHARACTER_SET.0
            && *dataset == UTF8_CODED_CHARACTER_SET.1
            && data == UTF8_MARKER
    });
    let decode = |bytes: &[u8]| -> String {
        if is_utf8 || std::str::from_utf8(bytes).is_ok() {
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            bytes.iter().map(|byte| latin1_char(*byte)).collect()
        }
    };
    let mut fields = MetadataFields::default();
    for (record, dataset, data) in datasets {
        if record != APPLICATION_RECORD {
            continue;
        }
        match dataset {
            OBJECT_NAME => fields.title = non_empty(decode(&data)),
            URGENCY => fields.urgency = decode(&data).trim().parse().ok(),
            CATEGORY => fields.category = non_empty(decode(&data)),
            SUPPLEMENTAL_CATEGORIES => {
                push_unique(&mut fields.supplemental_categories, decode(&data));
            }
            KEYWORDS => push_unique(&mut fields.keywords, decode(&data)),
            SPECIAL_INSTRUCTIONS => fields.instructions = non_empty(decode(&data)),
            DATE_CREATED => remember_iim_date(&mut fields, &decode(&data)),
            TIME_CREATED => remember_iim_time(&mut fields, &decode(&data)),
            BY_LINE => fields.creator = non_empty(decode(&data)),
            BY_LINE_TITLE => fields.creator_job_title = non_empty(decode(&data)),
            CITY => fields.city = non_empty(decode(&data)),
            SUB_LOCATION => fields.sublocation = non_empty(decode(&data)),
            PROVINCE_STATE => fields.province_state = non_empty(decode(&data)),
            COUNTRY_CODE => fields.country_code = non_empty(decode(&data)),
            COUNTRY => fields.country = non_empty(decode(&data)),
            TRANSMISSION_REFERENCE => fields.job_id = non_empty(decode(&data)),
            HEADLINE => fields.headline = non_empty(decode(&data)),
            CREDIT => fields.credit_line = non_empty(decode(&data)),
            SOURCE => fields.source = non_empty(decode(&data)),
            COPYRIGHT_NOTICE => fields.copyright_notice = non_empty(decode(&data)),
            CAPTION => fields.description = non_empty(decode(&data)),
            WRITER_EDITOR => fields.description_writer = non_empty(decode(&data)),
            _ => {}
        }
    }
    Ok(fields)
}

fn latin1_char(byte: u8) -> char {
    char::from_u32(u32::from(byte)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

fn non_empty(text: String) -> Option<String> {
    (!text.trim().is_empty()).then_some(text)
}

fn push_unique(items: &mut Vec<String>, item: String) {
    if !item.trim().is_empty() && !items.contains(&item) {
        items.push(item);
    }
}

fn remember_iim_date(fields: &mut MetadataFields, date: &str) {
    let digits: String = date.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != IIM_DATE_DIGITS {
        return;
    }
    fields.date_created = Some(format!(
        "{}-{}-{}",
        &digits[0..4],
        &digits[4..6],
        &digits[6..8]
    ));
}

fn remember_iim_time(fields: &mut MetadataFields, time: &str) {
    let Some(date) = fields
        .date_created
        .as_deref()
        .and_then(|created| created.get(..ISO_DATE_LENGTH))
    else {
        return;
    };
    let Some(iso_time) = iso_time_from_iim_time(time) else {
        return;
    };
    let date_with_time = format!("{date}T{iso_time}");
    fields.date_created = Some(date_with_time);
}

fn iso_time_from_iim_time(time: &str) -> Option<String> {
    if !time.is_ascii() {
        return None;
    }
    let (clock, zone) = match time.find(['+', '-']) {
        Some(zone_start) => time.split_at(zone_start),
        None => (time, ""),
    };
    let clock_digits: String = clock.chars().filter(char::is_ascii_digit).collect();
    if clock_digits.len() < IIM_TIME_DIGITS {
        return None;
    }
    let clock_time = format!(
        "{}:{}:{}",
        &clock_digits[0..2],
        &clock_digits[2..4],
        &clock_digits[4..6]
    );
    let iso_zone = iso_zone_from_iim_zone(zone).unwrap_or_default();
    Some(format!("{clock_time}{iso_zone}"))
}

fn iso_zone_from_iim_zone(zone: &str) -> Option<String> {
    let sign = zone.chars().next()?;
    let zone_digits: String = zone
        .chars()
        .filter(char::is_ascii_digit)
        .take(IIM_ZONE_DIGITS)
        .collect();
    if zone_digits.len() < IIM_ZONE_DIGITS {
        return None;
    }
    Some(format!(
        "{sign}{}:{}",
        &zone_digits[0..2],
        &zone_digits[2..4]
    ))
}

pub fn parse_datasets(block: &[u8]) -> Result<Vec<(u8, u8, Vec<u8>)>> {
    let mut datasets = Vec::new();
    let mut cursor = 0;
    while cursor < block.len() {
        if block[cursor] != DATASET_MARKER {
            return Err(MetaError::iim_corrupt(format!(
                "expected a dataset marker at byte {cursor}"
            )));
        }
        let Some(&record) = block.get(cursor + RECORD_NUMBER_OFFSET) else {
            return Err(MetaError::iim_corrupt("truncated record number"));
        };
        let Some(&dataset) = block.get(cursor + DATASET_NUMBER_OFFSET) else {
            return Err(MetaError::iim_corrupt("truncated dataset number"));
        };
        let mut length_cursor = cursor + DATASET_HEADER_BYTES;
        let Some(length_bytes) = block.get(length_cursor..length_cursor + SHORT_LENGTH_BYTES)
        else {
            return Err(MetaError::iim_corrupt("truncated data length"));
        };
        let mut data_length = usize::from(length_bytes[0]) << 8 | usize::from(length_bytes[1]);
        length_cursor += SHORT_LENGTH_BYTES;
        if data_length == usize::from(EXTENDED_LENGTH_TAG) {
            let Some(extended) = block.get(length_cursor..length_cursor + EXTENDED_LENGTH_BYTES)
            else {
                return Err(MetaError::iim_corrupt("truncated extended data length"));
            };
            data_length =
                u32::from_be_bytes([extended[0], extended[1], extended[2], extended[3]]) as usize;
            length_cursor += EXTENDED_LENGTH_BYTES;
        }
        let data_end = length_cursor + data_length;
        let data = block
            .get(length_cursor..data_end)
            .ok_or_else(|| MetaError::iim_corrupt("truncated dataset data"))?
            .to_vec();
        datasets.push((record, dataset, data));
        cursor = data_end;
    }
    Ok(datasets)
}

fn padded_to_even(length: usize) -> usize {
    length + length % 2
}

pub fn encode_irb(resources: &[ImageResource]) -> Vec<u8> {
    let mut block = Vec::new();
    for resource in resources {
        block.extend_from_slice(IRB_SIGNATURE);
        block.extend_from_slice(&resource.id.to_be_bytes());
        block.push(resource.name.len() as u8);
        block.extend_from_slice(&resource.name);
        let name_field_bytes = 1 + resource.name.len();
        let padded_name_field_bytes = padded_to_even(name_field_bytes);
        block.resize(block.len() + padded_name_field_bytes - name_field_bytes, 0);
        block.extend_from_slice(&(resource.data.len() as u32).to_be_bytes());
        block.extend_from_slice(&resource.data);
        let data_field_bytes = resource.data.len();
        let padded_data_field_bytes = padded_to_even(data_field_bytes);
        block.resize(block.len() + padded_data_field_bytes - data_field_bytes, 0);
    }
    debug_assert!(block.len() % 2 == 0);
    block
}

pub fn parse_irb(resources: &[u8]) -> Result<Vec<ImageResource>> {
    let mut cursor = 0;
    let mut parsed = Vec::new();
    while cursor < resources.len() {
        let has_signature =
            resources.get(cursor..cursor + IRB_SIGNATURE.len()) == Some(IRB_SIGNATURE);
        if !has_signature {
            return Err(MetaError::jpeg_corrupt(format!(
                "bad image resource signature at byte {cursor}"
            )));
        }
        cursor += IRB_SIGNATURE.len();
        let Some(id_bytes) = resources.get(cursor..cursor + RESOURCE_ID_BYTES) else {
            return Err(MetaError::jpeg_corrupt("truncated resource id"));
        };
        let id = u16::from_be_bytes([id_bytes[0], id_bytes[1]]);
        cursor += RESOURCE_ID_BYTES;
        let Some(&name_length) = resources.get(cursor) else {
            return Err(MetaError::jpeg_corrupt("truncated resource name"));
        };
        cursor += 1;
        let name = resources
            .get(cursor..cursor + name_length as usize)
            .unwrap_or_default()
            .to_vec();
        cursor += name_length as usize;
        let name_field_bytes = 1 + name_length as usize;
        let padded_name_field_bytes = padded_to_even(name_field_bytes);
        cursor += padded_name_field_bytes - name_field_bytes;
        let Some(size_bytes) = resources.get(cursor..cursor + RESOURCE_SIZE_BYTES) else {
            return Err(MetaError::jpeg_corrupt("truncated resource size"));
        };
        let size = u32::from_be_bytes([size_bytes[0], size_bytes[1], size_bytes[2], size_bytes[3]]);
        cursor += RESOURCE_SIZE_BYTES;
        let data_field_bytes = size as usize;
        let padded_data_field_bytes = padded_to_even(data_field_bytes);
        let data_end = cursor + data_field_bytes;
        let data = resources
            .get(cursor..data_end)
            .ok_or_else(|| MetaError::jpeg_corrupt("truncated resource data"))?
            .to_vec();
        parsed.push(ImageResource { id, name, data });
        cursor = data_end + padded_data_field_bytes - data_field_bytes;
    }
    Ok(parsed)
}

pub fn iim_resource(iim_block: &[u8]) -> ImageResource {
    ImageResource {
        id: IPTC_RESOURCE_ID,
        name: Vec::new(),
        data: iim_block.to_vec(),
    }
}

pub fn iptc_resources(resources: &[ImageResource]) -> impl Iterator<Item = &[u8]> {
    resources
        .iter()
        .filter(|resource| resource.id == IPTC_RESOURCE_ID)
        .map(|resource| resource.data.as_slice())
}

pub fn app13_payload(resources: &[ImageResource]) -> Vec<u8> {
    let mut payload = PHOTOSHOP_SIGNATURE.to_vec();
    payload.extend(encode_irb(resources));
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_fields() -> MetadataFields {
        MetadataFields {
            headline: Some("FCB 2–1 Sevilla".to_owned()),
            description: Some("Lewandowski scores\nthe winner".to_owned()),
            description_writer: Some("Ada Lind".to_owned()),
            title: Some("FCB-SEV-001".to_owned()),
            keywords: vec!["football".to_owned(), "la liga".to_owned()],
            creator: Some("Ada Lind".to_owned()),
            creator_job_title: Some("Staff photographer".to_owned()),
            credit_line: Some("Sportfotografen".to_owned()),
            source: Some("Sportfotografen".to_owned()),
            copyright_notice: Some("© Ada Lind".to_owned()),
            instructions: Some("Credit required".to_owned()),
            job_id: Some("JOB-2026-042".to_owned()),
            date_created: Some("2026-10-27T20:15:04".to_owned()),
            sublocation: Some("Spotify Camp Nou".to_owned()),
            city: Some("Barcelona".to_owned()),
            province_state: Some("Catalonia".to_owned()),
            country: Some("Spain".to_owned()),
            country_code: Some("ES".to_owned()),
            category: Some("SPO".to_owned()),
            supplemental_categories: vec!["soccer".to_owned()],
            urgency: Some(3),
            event: Some("La Liga".to_owned()),
            persons_shown: vec!["Lewandowski".to_owned()],
        }
    }

    #[test]
    fn round_trips_every_iim_field_with_the_utf8_marker() {
        let fields = sample_fields();
        let block = encode_iim(&fields).unwrap();
        assert!(block.windows(3).any(|window| window == UTF8_MARKER));
        let decoded = decode_iim(&block).unwrap();
        let mut expected = fields.clone();
        expected.event = None;
        expected.persons_shown = Vec::new();
        assert_eq!(decoded, expected);
    }

    #[test]
    fn an_empty_date_created_stays_absent() {
        let fields = MetadataFields {
            keywords: vec!["k".to_owned()],
            ..MetadataFields::default()
        };
        let block = encode_iim(&fields).unwrap();
        let datasets = parse_datasets(&block).unwrap();
        assert!(!datasets.iter().any(|(record, dataset, _)| {
            (*record, *dataset) == (APPLICATION_RECORD, DATE_CREATED)
        }));
        assert!(decode_iim(&block).unwrap().date_created.is_none());
    }

    #[test]
    fn a_broken_date_created_is_rejected() {
        let fields = MetadataFields {
            date_created: Some("2026-10-27 20:15".to_owned()),
            ..MetadataFields::default()
        };
        assert!(encode_iim(&fields).is_err());
    }

    #[test]
    fn a_date_only_value_round_trips_without_a_time() {
        let fields = MetadataFields {
            date_created: Some("2026-10-27".to_owned()),
            ..MetadataFields::default()
        };
        let decoded = decode_iim(&encode_iim(&fields).unwrap()).unwrap();
        assert_eq!(decoded.date_created.as_deref(), Some("2026-10-27"));
    }

    #[test]
    fn a_datetime_with_a_zone_round_trips_through_the_iim_pair() {
        let fields = MetadataFields {
            date_created: Some("2026-10-27T20:15:04+01:00".to_owned()),
            ..MetadataFields::default()
        };
        let decoded = decode_iim(&encode_iim(&fields).unwrap()).unwrap();
        assert_eq!(
            decoded.date_created.as_deref(),
            Some("2026-10-27T20:15:04+01:00")
        );
    }

    #[test]
    fn datasets_are_sorted_by_record_and_dataset_number() {
        let block = encode_iim(&sample_fields()).unwrap();
        let datasets = parse_datasets(&block).unwrap();
        let keys: Vec<(u8, u8)> = datasets.iter().map(|(r, d, _)| (*r, *d)).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn latin1_datasets_without_the_utf8_marker_decode_losslessly() {
        let mut block = vec![0x1c, 2, 25];
        block.extend_from_slice(&[0, 4]);
        let latin1: Vec<u8> = "ÅMÅL"
            .chars()
            .map(|character| character as u32 as u8)
            .collect();
        block.extend_from_slice(&latin1);
        let decoded = decode_iim(&block).unwrap();
        assert_eq!(decoded.keywords, ["ÅMÅL"]);
    }

    #[test]
    fn a_time_created_with_a_non_ascii_byte_is_ignored_and_the_date_is_kept() {
        let mut block = dataset(2, b"20261027", 55);
        block.extend_from_slice(&dataset(2, b"20150\x80+0100", 60));
        let decoded = decode_iim(&block).unwrap();
        assert_eq!(decoded.date_created.as_deref(), Some("2026-10-27"));
    }

    #[test]
    fn a_time_created_with_a_non_ascii_zone_is_ignored_and_the_date_is_kept() {
        let mut block = dataset(2, b"20261027", 55);
        block.extend_from_slice(&dataset(2, "201500\u{b1}0100".as_bytes(), 60));
        let decoded = decode_iim(&block).unwrap();
        assert_eq!(decoded.date_created.as_deref(), Some("2026-10-27"));
    }

    #[test]
    fn a_time_created_without_a_zone_is_added_to_the_date() {
        let mut block = dataset(2, b"20261027", 55);
        block.extend_from_slice(&dataset(2, b"201504", 60));
        let decoded = decode_iim(&block).unwrap();
        assert_eq!(decoded.date_created.as_deref(), Some("2026-10-27T20:15:04"));
    }

    #[test]
    fn a_time_created_with_an_incomplete_zone_keeps_the_time_without_a_zone() {
        let mut block = dataset(2, b"20261027", 55);
        block.extend_from_slice(&dataset(2, b"201504+01", 60));
        let decoded = decode_iim(&block).unwrap();
        assert_eq!(decoded.date_created.as_deref(), Some("2026-10-27T20:15:04"));
    }

    #[test]
    fn a_truncated_dataset_is_an_error() {
        assert!(parse_datasets(&[0x1c, 2, 25, 0]).is_err());
        assert!(parse_datasets(&[0x00]).is_err());
    }

    #[test]
    fn wraps_and_unwraps_a_photoshop_irb() {
        let iim_block = encode_iim(&sample_fields()).unwrap();
        let resources = vec![
            ImageResource {
                id: 0x0305,
                name: b"resolution".to_vec(),
                data: vec![1, 2, 3, 4],
            },
            iim_resource(&iim_block),
        ];
        let irb = encode_irb(&resources);
        assert_eq!(parse_irb(&irb).unwrap(), resources);
        let wrapped = app13_payload(&resources);
        assert!(wrapped.starts_with(PHOTOSHOP_SIGNATURE));
        let after_signature = &wrapped[PHOTOSHOP_SIGNATURE.len()..];
        assert_eq!(parse_irb(after_signature).unwrap(), resources);
    }

    #[test]
    fn an_odd_resource_size_is_padded_to_an_even_boundary() {
        let resources = vec![ImageResource {
            id: 0x0404,
            name: Vec::new(),
            data: vec![1, 2, 3],
        }];
        let irb = encode_irb(&resources);
        assert_eq!(irb.len() % 2, 0);
        assert_eq!(parse_irb(&irb).unwrap(), resources);
    }

    #[test]
    fn finds_the_iptc_resources_among_others() {
        let iim_block = encode_iim(&MetadataFields::default()).unwrap();
        let resources = vec![
            ImageResource {
                id: 0x0305,
                name: Vec::new(),
                data: vec![0, 1],
            },
            iim_resource(&iim_block),
        ];
        let found: Vec<&[u8]> = iptc_resources(&resources).collect();
        assert_eq!(found, vec![iim_block.as_slice()]);
    }

    fn dataset(record: u8, data: &[u8], dataset_number: u8) -> Vec<u8> {
        let mut block = vec![0x1c, record, dataset_number];
        block.extend_from_slice(&(data.len() as u16).to_be_bytes());
        block.extend_from_slice(data);
        block
    }

    #[test]
    fn merging_iim_keeps_unknown_datasets_and_untouched_fields_byte_identical() {
        let mut existing = Vec::new();
        existing.extend_from_slice(&dataset(1, UTF8_MARKER, 90));
        existing.extend_from_slice(&dataset(2, &[0x00, 0x04], 0));
        existing.extend_from_slice(&dataset(2, b"football", 25));
        existing.extend_from_slice(&dataset(2, b"FIXTURE", 22));
        existing.extend_from_slice(&dataset(2, "Malmö".as_bytes(), 90));
        let fields = MetadataFields {
            keywords: vec!["football".to_owned()],
            city: Some("Stockholm".to_owned()),
            ..MetadataFields::default()
        };
        let merged = encode_iim_merged(&fields, &existing).unwrap();
        let datasets = parse_datasets(&merged).unwrap();
        let keywords_dataset = datasets
            .iter()
            .find(|(record, number, _)| (*record, *number) == (2, 25))
            .expect("the untouched keywords dataset");
        assert_eq!(keywords_dataset.2, b"football".to_vec());
        let fixture_dataset = datasets
            .iter()
            .find(|(record, number, _)| (*record, *number) == (2, 22))
            .expect("the unknown dataset kept as is");
        assert_eq!(fixture_dataset.2, b"FIXTURE".to_vec());
        let city_dataset = datasets
            .iter()
            .find(|(record, number, _)| (*record, *number) == (2, 90))
            .expect("the replaced city dataset");
        assert_eq!(city_dataset.2, b"Stockholm".to_vec());
        let decoded = decode_iim(&merged).unwrap();
        assert_eq!(decoded.keywords, ["football"]);
        assert_eq!(decoded.city.as_deref(), Some("Stockholm"));
    }

    #[test]
    fn merging_iim_without_the_utf8_marker_regenerates_the_whole_block() {
        let mut latin1_block = Vec::new();
        latin1_block.extend_from_slice(&dataset(2, &[0x00, 0x04], 0));
        let latin1_city: Vec<u8> = "Malm\u{f6}"
            .chars()
            .map(|character| character as u32 as u8)
            .collect();
        latin1_block.extend_from_slice(&dataset(2, &latin1_city, 90));
        let fields = MetadataFields {
            city: Some("Malm\u{f6}".to_owned()),
            ..MetadataFields::default()
        };
        let merged = encode_iim_merged(&fields, &latin1_block).unwrap();
        assert_eq!(merged, encode_iim(&fields).unwrap());
    }

    #[test]
    fn merging_iim_into_an_empty_block_encodes_everything() {
        let fields = MetadataFields {
            city: Some("Stockholm".to_owned()),
            ..MetadataFields::default()
        };
        assert_eq!(
            encode_iim_merged(&fields, &[]).unwrap(),
            encode_iim(&fields).unwrap()
        );
    }

    #[test]
    fn merging_iim_over_a_broken_block_encodes_everything() {
        let fields = MetadataFields {
            city: Some("Stockholm".to_owned()),
            ..MetadataFields::default()
        };
        assert_eq!(
            encode_iim_merged(&fields, &[0x1c, 2, 25, 0]).unwrap(),
            encode_iim(&fields).unwrap()
        );
    }

    #[test]
    fn merging_iim_drops_a_cleared_field() {
        let existing = encode_iim(&MetadataFields {
            city: Some("Malm\u{f6}".to_owned()),
            ..MetadataFields::default()
        })
        .unwrap();
        let merged = encode_iim_merged(&MetadataFields::default(), &existing).unwrap();
        let datasets = parse_datasets(&merged).unwrap();
        assert!(
            !datasets
                .iter()
                .any(|(record, number, _)| (*record, *number) == (2, 90))
        );
    }
}
