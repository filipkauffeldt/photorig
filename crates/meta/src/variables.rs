use std::fmt::Write;

use chrono::format::strftime::StrftimeItems;
use chrono::{Datelike, NaiveDateTime, Timelike};

use photorig_core::{MetadataFields, ShootingData};

use crate::codes::ReplacedRange;
use crate::digital_source::digital_source_type_name;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExpansionContext {
    pub file_path: Option<String>,
    pub photo_folder: Option<String>,
    pub file_name: Option<String>,
    pub file_name_base: Option<String>,
    /// Where the file was on its card. A hot code's lookup sees it in place of `file_path`.
    pub path_on_card: Option<String>,
    pub capture_time: Option<String>,
    pub file_modified_time: Option<String>,
    pub now: Option<NaiveDateTime>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub camera_serial: Option<String>,
    pub shooting: ShootingData,
    pub fields: Option<MetadataFields>,
    pub sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VariableExpansion {
    pub text: String,
    pub unknown_variables: Vec<String>,
    pub edits: Vec<ReplacedRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DateParts {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    millisecond: u32,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

pub fn expand_variables(text: &str, context: &ExpansionContext) -> VariableExpansion {
    let mut outcome = VariableExpansion::default();
    let mut output = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(open) = text[index..].find('{') {
        let open = index + open;
        output.push_str(&text[index..open]);
        match token_after_open_brace(text, open) {
            None => {
                output.push('{');
                index = open + 1;
            }
            Some((raw, close)) => {
                match resolved_token_value(raw, context) {
                    Some(value) => {
                        let new_from = output.len();
                        output.push_str(&value);
                        outcome.edits.push(ReplacedRange {
                            from: open,
                            to: close + 1,
                            new_from,
                            new_to: output.len(),
                        });
                    }
                    None => {
                        output.push_str(&text[open..close + 1]);
                        push_unique(&mut outcome.unknown_variables, raw);
                    }
                }
                index = close + 1;
            }
        }
    }
    output.push_str(&text[index..]);
    outcome.text = output;
    outcome
}

fn token_after_open_brace(text: &str, open: usize) -> Option<(&str, usize)> {
    let mut cursor = open + 1;
    while cursor < text.len() {
        let character = text[cursor..].chars().next()?;
        match character {
            '}' => {
                let raw = &text[open + 1..cursor];
                if raw.is_empty() {
                    return None;
                }
                return Some((raw, cursor));
            }
            '{' | '\r' | '\n' => return None,
            _ => cursor += character.len_utf8(),
        }
    }
    None
}

fn resolved_token_value(raw: &str, context: &ExpansionContext) -> Option<String> {
    let trimmed = raw.trim();
    let lowered = trimmed.to_lowercase();
    if let Some(width) = sequence_width_of(&lowered) {
        let sequence = context.sequence?;
        return Some(format!("{sequence:0width$}"));
    }
    if lowered.starts_with("date:") {
        let pattern = &trimmed["date:".len()..];
        return format_capture_date(resolve_date_parts(context), pattern);
    }
    match character_slice_of(&lowered) {
        Some((name, start, length)) => resolve_variable(name, context)
            .map(|value| value.chars().skip(start).take(length).collect()),
        None => resolve_variable(&lowered, context),
    }
}

// Photo Mechanic's `{variable:start,length}`.
fn character_slice_of(variable: &str) -> Option<(&str, usize, usize)> {
    let (name, slice) = variable.split_once(':')?;
    let (start, length) = slice.split_once(',')?;
    Some((
        name.trim_end(),
        start.trim().parse().ok()?,
        length.trim().parse().ok()?,
    ))
}

fn sequence_width_of(name: &str) -> Option<usize> {
    let width = name.strip_prefix("seq:")?.parse::<usize>().ok()?;
    (1..=20).contains(&width).then_some(width)
}

fn resolve_variable(name: &str, context: &ExpansionContext) -> Option<String> {
    let parts = resolve_date_parts(context);
    match name {
        "filename" | "file" => Some(file_name_of(context)),
        "filenamebase" | "fbas" => Some(file_name_base_of(context)),
        "folder" | "fldr" => Some(folder_name_of(context)),
        "folderpath" | "fpth" => Some(folder_path_of(context)),
        "photofolder" => Some(context.photo_folder.clone().unwrap_or_default()),
        "path" => Some(context.file_path.clone().unwrap_or_default()),
        "date" | "shot" => Some(format!(
            "{:04}-{:02}-{:02}",
            parts.year, parts.month, parts.day
        )),
        "time" => Some(format!(
            "{:02}:{:02}:{:02}",
            parts.hour, parts.minute, parts.second
        )),
        "year4" | "yr4" => Some(parts.year.to_string()),
        "year2" | "yr2" => Some(format!("{:02}", parts.year % 100)),
        "month" | "mn" => Some(parts.month.to_string()),
        "month0" | "mn0" => Some(format!("{:02}", parts.month)),
        "day" => Some(parts.day.to_string()),
        "day0" => Some(format!("{:02}", parts.day)),
        "hour" => Some(twelve_hour(parts.hour).to_string()),
        "hour0" | "hr0" => Some(format!("{:02}", twelve_hour(parts.hour))),
        "hour24" | "h24" => Some(format!("{:02}", parts.hour)),
        "minute" | "min" => Some(format!("{:02}", parts.minute)),
        "second" | "sec" => Some(format!("{:02}", parts.second)),
        "subsecond" | "ssec" => Some(if parts.millisecond == 0 {
            String::new()
        } else {
            format!("{:03}", parts.millisecond)
        }),
        "ampm" => Some(if parts.hour < 12 { "AM" } else { "PM" }.to_owned()),
        "dow" => Some(day_of_week_name(parts).to_owned()),
        "dow3" => Some(day_of_week_name(parts)[..3].to_owned()),
        "monthname" | "mnn" => Some(month_name(parts).to_owned()),
        "monthname3" | "mnn3" => Some(month_name(parts)[..3].to_owned()),
        "monthnameap" | "mnap" => Some(format!("{}.", &month_name(parts)[..3])),
        "datesort" | "dats" => Some(format!(
            "{:04}{:02}{:02}",
            parts.year, parts.month, parts.day
        )),
        "datesortdash" | "dtsd" => Some(format!(
            "{:04}-{:02}-{:02}",
            parts.year, parts.month, parts.day
        )),
        "timesort" | "tims" => Some(format!(
            "{:02}{:02}{:02}",
            parts.hour, parts.minute, parts.second
        )),
        "timesortdash" | "tmsd" => Some(format!(
            "{:02}-{:02}-{:02}",
            parts.hour, parts.minute, parts.second
        )),
        "datemil" | "datm" => Some(format!(
            "{:02}{}{:02}",
            parts.day,
            month_name(parts)[..3].to_uppercase(),
            parts.year % 100
        )),
        "now" => {
            let now_parts = now_parts(context);
            Some(format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                now_parts.year,
                now_parts.month,
                now_parts.day,
                now_parts.hour,
                now_parts.minute,
                now_parts.second
            ))
        }
        "today" | "tday" => {
            let now_parts = now_parts(context);
            Some(format!(
                "{:04}-{:02}-{:02}",
                now_parts.year, now_parts.month, now_parts.day
            ))
        }
        "make" => Some(context.camera_make.clone().unwrap_or_default()),
        "model" | "modl" | "camera" => Some(context.camera_model.clone().unwrap_or_default()),
        "serial" | "serialnum" | "snum" => Some(context.camera_serial.clone().unwrap_or_default()),
        "shutter" | "ss" => Some(context.shooting.shutter_text().unwrap_or_default()),
        "aperture" | "f" => Some(context.shooting.aperture_text().unwrap_or_default()),
        "iso" => Some(context.shooting.iso_text().unwrap_or_default()),
        "exposurecomp" | "comp" => Some(
            context
                .shooting
                .exposure_compensation_text()
                .unwrap_or_default(),
        ),
        "focallength" | "lens" => Some(context.shooting.focal_length_text().unwrap_or_default()),
        "lenstype" | "lt" => Some(context.shooting.lens.clone().unwrap_or_default()),
        "sequence" | "seqn" | "auto" | "seq" => {
            context.sequence.map(|sequence| sequence.to_string())
        }
        "nl" => Some("\n".to_owned()),
        "tab" => Some("\t".to_owned()),
        "iptcdate" | "idat" => Some(iptc_date_of(context)),
        "iptctime" | "itim" => Some(iptc_time_of(context)),
        "caption" | "capt" => Some(iptc_scalar_of(context, |fields| fields.description.clone())),
        "headline" | "head" => Some(iptc_scalar_of(context, |fields| fields.headline.clone())),
        "keywords" | "keyw" => Some(iptc_scalar_of(context, |fields| {
            (!fields.keywords.is_empty()).then(|| fields.keywords.join(", "))
        })),
        "byline" | "byln" | "name" | "photog" | "phtg" | "photographer" => {
            Some(iptc_scalar_of(context, |fields| fields.creator.clone()))
        }
        "title" | "titl" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_job_title.clone()
        })),
        "credit" | "cred" => Some(iptc_scalar_of(context, |fields| fields.credit_line.clone())),
        "source" | "srce" => Some(iptc_scalar_of(context, |fields| fields.source.clone())),
        "copyright" | "copy" => Some(iptc_scalar_of(context, |fields| {
            fields.copyright_notice.clone()
        })),
        "city" => Some(iptc_scalar_of(context, |fields| fields.city.clone())),
        "state" | "stat" | "province" | "prov" => Some(iptc_scalar_of(context, |fields| {
            fields.province_state.clone()
        })),
        "country" | "cnty" => Some(iptc_scalar_of(context, |fields| fields.country.clone())),
        "countrycode" | "ccod" => Some(iptc_scalar_of(context, |fields| {
            fields.country_code.clone()
        })),
        "location" | "loc" => Some(iptc_scalar_of(context, |fields| fields.sublocation.clone())),
        "event" | "evnt" => Some(iptc_scalar_of(context, |fields| fields.event.clone())),
        "object" | "objt" | "slug" | "objectname" | "iptctitle" => {
            Some(iptc_scalar_of(context, |fields| fields.title.clone()))
        }
        "transref" | "tref" | "jobid" => {
            Some(iptc_scalar_of(context, |fields| fields.job_id.clone()))
        }
        "instructions" | "inst" => Some(iptc_scalar_of(context, |fields| {
            fields.instructions.clone()
        })),
        "captionwriter" | "cwrt" => Some(iptc_scalar_of(context, |fields| {
            fields.description_writer.clone()
        })),
        "usageterms" => Some(iptc_scalar_of(context, |fields| fields.usage_terms.clone())),
        "webstatement" => Some(iptc_scalar_of(context, |fields| {
            fields.web_statement.clone()
        })),
        "digitalsourcetype" => Some(iptc_scalar_of(context, |fields| {
            (fields.digital_source_type.as_deref())
                .map(|uri| digital_source_type_name(uri).to_owned())
        })),
        "creatoraddress" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_address.clone()
        })),
        "creatorcity" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_city.clone()
        })),
        "creatorregion" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_region.clone()
        })),
        "creatorpostalcode" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_postal_code.clone()
        })),
        "creatorcountry" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_country.clone()
        })),
        "creatoremail" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_email.clone()
        })),
        "creatorphone" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_phone.clone()
        })),
        "creatorwebsite" => Some(iptc_scalar_of(context, |fields| {
            fields.creator_website.clone()
        })),
        "alttext" => Some(iptc_scalar_of(context, |fields| fields.alt_text.clone())),
        "extendeddescription" => Some(iptc_scalar_of(context, |fields| {
            fields.extended_description.clone()
        })),
        _ => None,
    }
}

fn format_capture_date(parts: DateParts, pattern: &str) -> Option<String> {
    if pattern.is_empty() {
        return Some(format!(
            "{:04}-{:02}-{:02}",
            parts.year, parts.month, parts.day
        ));
    }
    if pattern.contains('%') {
        let date_time = NaiveDateTime::new(
            chrono::NaiveDate::from_ymd_opt(parts.year as i32, parts.month, parts.day)
                .unwrap_or_default(),
            chrono::NaiveTime::from_hms_opt(parts.hour, parts.minute, parts.second)
                .unwrap_or_default(),
        );
        return strftime_without_timezone(date_time, pattern);
    }
    Some(replace_photo_mechanic_date_tokens(parts, pattern))
}

fn strftime_without_timezone(date_time: NaiveDateTime, pattern: &str) -> Option<String> {
    let mut formatted = String::new();
    write!(
        formatted,
        "{}",
        date_time.format_with_items(StrftimeItems::new(pattern))
    )
    .ok()?;
    Some(formatted)
}

fn replace_photo_mechanic_date_tokens(parts: DateParts, pattern: &str) -> String {
    let tokens = [
        ("YYYY", parts.year.to_string()),
        ("MM", format!("{:02}", parts.month)),
        ("DD", format!("{:02}", parts.day)),
        ("HH", format!("{:02}", parts.hour)),
        ("mm", format!("{:02}", parts.minute)),
        ("ss", format!("{:02}", parts.second)),
    ];
    let mut output = String::with_capacity(pattern.len());
    let mut index = 0;
    'outer: while index < pattern.len() {
        for (token, value) in &tokens {
            if pattern[index..].starts_with(*token) {
                output.push_str(value);
                index += token.len();
                continue 'outer;
            }
        }
        let character = pattern[index..].chars().next().unwrap_or_default();
        output.push(character);
        index += character.len_utf8();
    }
    output
}

fn resolve_date_parts(context: &ExpansionContext) -> DateParts {
    let source = context
        .capture_time
        .as_deref()
        .or(context.file_modified_time.as_deref());
    match source.and_then(parse_date_parts) {
        Some(parts) => parts,
        None => now_parts(context),
    }
}

fn now_parts(context: &ExpansionContext) -> DateParts {
    let now = context
        .now
        .unwrap_or_else(|| chrono::Local::now().naive_local());
    DateParts {
        year: now.year() as u32,
        month: now.month(),
        day: now.day(),
        hour: now.hour(),
        minute: now.minute(),
        second: now.second(),
        millisecond: (now.nanosecond() / 1_000_000) % 1000,
    }
}

fn parse_date_parts(text: &str) -> Option<DateParts> {
    let bytes = text.trim().as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let year = ascii_digits(&bytes[0..4])?;
    if !matches!(bytes[4], b'-' | b':') {
        return None;
    }
    let month = ascii_digits(&bytes[5..7])?;
    if !matches!(bytes[7], b'-' | b':') {
        return None;
    }
    let day = ascii_digits(&bytes[8..10])?;
    let mut cursor = 10;
    let mut hour = 0;
    let mut minute = 0;
    let mut second = 0;
    let mut millisecond = 0;
    if cursor < bytes.len() {
        if !matches!(bytes[cursor], b'T' | b' ') {
            return None;
        }
        cursor += 1;
        hour = ascii_digits(bytes.get(cursor..cursor + 2)?)?;
        if bytes.get(cursor + 2) != Some(&b':') {
            return None;
        }
        minute = ascii_digits(bytes.get(cursor + 3..cursor + 5)?)?;
        cursor += 5;
        if bytes.get(cursor) == Some(&b':') {
            second = ascii_digits(bytes.get(cursor + 1..cursor + 3)?)?;
            cursor += 3;
        }
        if bytes.get(cursor) == Some(&b'.') {
            cursor += 1;
            let fraction: Vec<u8> = bytes[cursor..]
                .iter()
                .copied()
                .take_while(u8::is_ascii_digit)
                .collect();
            if fraction.is_empty() {
                return None;
            }
            let mut padded = String::new();
            for digit in fraction.iter().take(3) {
                padded.push(*digit as char);
            }
            while padded.len() < 3 {
                padded.push('0');
            }
            millisecond = padded.parse().ok()?;
            cursor += fraction.len();
        }
        if bytes.get(cursor) == Some(&b'Z') {
            cursor += 1;
        } else if matches!(bytes.get(cursor), Some(&b'+') | Some(&b'-')) {
            cursor += 1;
            ascii_digits(bytes.get(cursor..cursor + 2)?)?;
            cursor += 2;
            if bytes.get(cursor) == Some(&b':') {
                cursor += 1;
            }
            ascii_digits(bytes.get(cursor..cursor + 2)?)?;
            cursor += 2;
        }
    }
    if cursor != bytes.len() {
        return None;
    }
    Some(DateParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
        millisecond,
    })
}

fn ascii_digits(bytes: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn twelve_hour(hour: u32) -> u32 {
    match hour % 12 {
        0 => 12,
        other => other,
    }
}

fn month_name(parts: DateParts) -> &'static str {
    MONTHS
        .get(parts.month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("")
}

fn day_of_week_name(parts: DateParts) -> &'static str {
    DAYS.get(day_of_week(parts.year, parts.month, parts.day) as usize)
        .copied()
        .unwrap_or("")
}

fn day_of_week(year: u32, month: u32, day: u32) -> u32 {
    const MONTH_OFFSETS: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let shifted_year = if month < 3 {
        year.saturating_sub(1)
    } else {
        year
    };
    (shifted_year + shifted_year / 4 - shifted_year / 100
        + shifted_year / 400
        + MONTH_OFFSETS[(month.saturating_sub(1) as usize).min(11)]
        + day)
        % 7
}

fn file_name_of(context: &ExpansionContext) -> String {
    if let Some(file_name) = &context.file_name {
        return file_name.clone();
    }
    context
        .file_path
        .as_deref()
        .map(base_name)
        .unwrap_or_default()
}

fn file_name_base_of(context: &ExpansionContext) -> String {
    if let Some(file_name_base) = &context.file_name_base {
        return file_name_base.clone();
    }
    let file_name = file_name_of(context);
    match file_name.rfind('.') {
        Some(index) if index > 0 => file_name[..index].to_owned(),
        _ => file_name,
    }
}

pub(crate) fn folder_name_of(context: &ExpansionContext) -> String {
    context
        .file_path
        .as_deref()
        .map(|path| base_name(&directory_of(path)))
        .unwrap_or_default()
}

fn folder_path_of(context: &ExpansionContext) -> String {
    context
        .file_path
        .as_deref()
        .map(directory_of)
        .unwrap_or_default()
}

fn base_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(index) => trimmed[index + 1..].to_owned(),
        None => trimmed.to_owned(),
    }
}

fn directory_of(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        None => ".".to_owned(),
        Some(0) => trimmed[..1].to_owned(),
        Some(index) => trimmed[..index].to_owned(),
    }
}

fn iptc_date_of(context: &ExpansionContext) -> String {
    let value = context
        .fields
        .as_ref()
        .and_then(|fields| fields.date_created.clone())
        .unwrap_or_default();
    value.get(..10).unwrap_or(&value).replace('-', "")
}

fn iptc_time_of(context: &ExpansionContext) -> String {
    let value = context
        .fields
        .as_ref()
        .and_then(|fields| fields.date_created.clone())
        .unwrap_or_default();
    match value.find('T') {
        Some(position) => value
            .get(position + 1..position + 9)
            .unwrap_or_default()
            .replace(':', ""),
        None => String::new(),
    }
}

fn iptc_scalar_of(
    context: &ExpansionContext,
    field: impl Fn(&MetadataFields) -> Option<String>,
) -> String {
    context.fields.as_ref().and_then(field).unwrap_or_default()
}

fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_now() -> NaiveDateTime {
        chrono::DateTime::from_timestamp(1704164645, 0)
            .expect("a valid test timestamp")
            .naive_utc()
    }

    fn sample_context() -> ExpansionContext {
        ExpansionContext {
            file_path: Some("/photos/day1/ABC123.NEF".to_owned()),
            photo_folder: Some("/photos/day1".to_owned()),
            capture_time: Some("2024-05-06T19:08:09".to_owned()),
            now: Some(sample_now()),
            camera_make: Some("NIKON CORPORATION".to_owned()),
            camera_model: Some("NIKON Z 6".to_owned()),
            camera_serial: Some("6001234".to_owned()),
            fields: Some(MetadataFields {
                headline: Some("H".to_owned()),
                description: Some("C".to_owned()),
                description_writer: Some("CW".to_owned()),
                title: Some("Obj".to_owned()),
                keywords: vec!["k1".to_owned(), "k2".to_owned()],
                creator: Some("Ada".to_owned()),
                creator_job_title: Some("Staff".to_owned()),
                credit_line: Some("Cr".to_owned()),
                source: Some("Src".to_owned()),
                copyright_notice: Some("©".to_owned()),
                instructions: Some("Inst".to_owned()),
                job_id: Some("J-1".to_owned()),
                date_created: Some("2024-05-06T19:08:09".to_owned()),
                sublocation: Some("Gamla Ullevi".to_owned()),
                city: Some("Göteborg".to_owned()),
                province_state: Some("VG".to_owned()),
                country: Some("Sweden".to_owned()),
                country_code: Some("SE".to_owned()),
                category: None,
                supplemental_categories: Vec::new(),
                urgency: None,
                event: Some("Event".to_owned()),
                persons_shown: Vec::new(),
                ..MetadataFields::default()
            }),
            sequence: Some(7),
            ..ExpansionContext::default()
        }
    }

    fn context_with_shooting(shooting: ShootingData) -> ExpansionContext {
        ExpansionContext {
            shooting,
            ..ExpansionContext::default()
        }
    }

    fn z_6_shot() -> ShootingData {
        ShootingData {
            shutter_seconds: Some(1.0 / 500.0),
            f_number: Some(4.0),
            iso: Some(1600),
            exposure_compensation_stops: Some(-1.0 / 3.0),
            focal_length_millimetres: Some(35.0),
            lens: Some("NIKKOR Z 24-70mm f/2.8 S".to_owned()),
        }
    }

    #[test]
    fn expands_the_exposure_variables_from_the_shooting_data() {
        let context = context_with_shooting(z_6_shot());
        for (variable, expected) in [
            ("{shutter}", "1/500"),
            ("{ss}", "1/500"),
            ("{aperture}", "f/4"),
            ("{f}", "f/4"),
            ("{iso}", "1600"),
            ("{exposurecomp}", "-0.3"),
            ("{comp}", "-0.3"),
            ("{focallength}", "35"),
            ("{lens}", "35"),
            ("{lenstype}", "NIKKOR Z 24-70mm f/2.8 S"),
            ("{lt}", "NIKKOR Z 24-70mm f/2.8 S"),
        ] {
            let expansion = expand_variables(variable, &context);

            assert_eq!(expansion.text, expected, "{variable}");
            assert!(expansion.unknown_variables.is_empty(), "{variable}");
        }
    }

    #[test]
    fn exposure_variables_combine_with_other_text() {
        let context = context_with_shooting(z_6_shot());

        let expansion = expand_variables(
            "{shutter} {aperture} ISO {iso} @ {focallength} mm",
            &context,
        );

        assert_eq!(expansion.text, "1/500 f/4 ISO 1600 @ 35 mm");
    }

    #[test]
    fn exposure_variables_are_empty_when_the_file_does_not_say() {
        let context = context_with_shooting(ShootingData::default());

        let expansion = expand_variables(
            "[{shutter}|{aperture}|{iso}|{exposurecomp}|{focallength}|{lens}]",
            &context,
        );

        assert_eq!(expansion.text, "[|||||]");
        assert!(expansion.unknown_variables.is_empty());
    }

    #[test]
    fn a_compensation_of_zero_expands_to_nothing() {
        let level = ShootingData {
            exposure_compensation_stops: Some(0.0),
            ..z_6_shot()
        };

        let expansion = expand_variables("{exposurecomp}", &context_with_shooting(level));

        assert_eq!(expansion.text, "");
    }

    #[test]
    fn expands_the_photomechanic_variables() {
        let context = sample_context();
        for (name, expected) in [
            ("filename", "ABC123.NEF"),
            ("file", "ABC123.NEF"),
            ("filenamebase", "ABC123"),
            ("fbas", "ABC123"),
            ("folder", "day1"),
            ("fldr", "day1"),
            ("folderpath", "/photos/day1"),
            ("photofolder", "/photos/day1"),
            ("path", "/photos/day1/ABC123.NEF"),
            ("date", "2024-05-06"),
            ("shot", "2024-05-06"),
            ("time", "19:08:09"),
            ("year4", "2024"),
            ("yr4", "2024"),
            ("year2", "24"),
            ("yr2", "24"),
            ("month", "5"),
            ("mn", "5"),
            ("month0", "05"),
            ("mn0", "05"),
            ("day", "6"),
            ("day0", "06"),
            ("hour", "7"),
            ("hour0", "07"),
            ("hr0", "07"),
            ("hour24", "19"),
            ("h24", "19"),
            ("minute", "08"),
            ("min", "08"),
            ("second", "09"),
            ("sec", "09"),
            ("ampm", "PM"),
            ("dow", "Monday"),
            ("dow3", "Mon"),
            ("monthname", "May"),
            ("mnn", "May"),
            ("monthname3", "May"),
            ("mnn3", "May"),
            ("monthnameap", "May."),
            ("mnap", "May."),
            ("datesort", "20240506"),
            ("dats", "20240506"),
            ("datesortdash", "2024-05-06"),
            ("dtsd", "2024-05-06"),
            ("timesort", "190809"),
            ("tims", "190809"),
            ("timesortdash", "19-08-09"),
            ("tmsd", "19-08-09"),
            ("datemil", "06MAY24"),
            ("datm", "06MAY24"),
            ("now", "2024-01-02 03:04:05"),
            ("today", "2024-01-02"),
            ("tday", "2024-01-02"),
            ("make", "NIKON CORPORATION"),
            ("model", "NIKON Z 6"),
            ("modl", "NIKON Z 6"),
            ("camera", "NIKON Z 6"),
            ("serial", "6001234"),
            ("serialnum", "6001234"),
            ("snum", "6001234"),
            ("sequence", "7"),
            ("seqn", "7"),
            ("auto", "7"),
            ("seq", "7"),
            ("seq:4", "0007"),
            ("seq:1", "7"),
            ("iptcdate", "20240506"),
            ("idat", "20240506"),
            ("iptctime", "190809"),
            ("itim", "190809"),
            ("nl", "\n"),
            ("tab", "\t"),
        ] {
            let expansion = expand_variables(&format!("{{{name}}}"), &context);
            assert_eq!(expansion.text, expected, "{name}");
            assert!(expansion.unknown_variables.is_empty(), "{name}");
        }
    }

    #[test]
    fn expands_the_iptc_field_variables() {
        let context = sample_context();
        for (name, expected) in [
            ("caption", "C"),
            ("capt", "C"),
            ("headline", "H"),
            ("head", "H"),
            ("keywords", "k1, k2"),
            ("keyw", "k1, k2"),
            ("byline", "Ada"),
            ("byln", "Ada"),
            ("name", "Ada"),
            ("photog", "Ada"),
            ("phtg", "Ada"),
            ("photographer", "Ada"),
            ("title", "Staff"),
            ("titl", "Staff"),
            ("credit", "Cr"),
            ("cred", "Cr"),
            ("source", "Src"),
            ("srce", "Src"),
            ("copyright", "©"),
            ("copy", "©"),
            ("city", "Göteborg"),
            ("state", "VG"),
            ("stat", "VG"),
            ("province", "VG"),
            ("prov", "VG"),
            ("country", "Sweden"),
            ("cnty", "Sweden"),
            ("countrycode", "SE"),
            ("ccod", "SE"),
            ("location", "Gamla Ullevi"),
            ("loc", "Gamla Ullevi"),
            ("event", "Event"),
            ("evnt", "Event"),
            ("object", "Obj"),
            ("objt", "Obj"),
            ("slug", "Obj"),
            ("objectname", "Obj"),
            ("iptctitle", "Obj"),
            ("transref", "J-1"),
            ("tref", "J-1"),
            ("jobid", "J-1"),
            ("instructions", "Inst"),
            ("inst", "Inst"),
            ("captionwriter", "CW"),
            ("cwrt", "CW"),
        ] {
            let expansion = expand_variables(&format!("{{{name}}}"), &context);
            assert_eq!(expansion.text, expected, "{name}");
        }
    }

    #[test]
    fn variable_names_match_case_insensitively_and_report_as_typed() {
        let context = sample_context();
        let expansion = expand_variables("{CITY} { FileName }", &context);
        assert_eq!(expansion.text, "Göteborg ABC123.NEF");
        assert!(expansion.unknown_variables.is_empty());
    }

    #[test]
    fn accepts_exif_style_capture_times() {
        let context = ExpansionContext {
            capture_time: Some("2024:05:06 19:08:09".to_owned()),
            ..ExpansionContext::default()
        };
        let expansion = expand_variables("{date} {time}", &context);
        assert_eq!(expansion.text, "2024-05-06 19:08:09");
    }

    #[test]
    fn uses_the_wall_clock_components_of_a_capture_time_with_an_offset() {
        let context = ExpansionContext {
            capture_time: Some("2024-05-06T19:08:09-05:00".to_owned()),
            ..ExpansionContext::default()
        };
        let expansion = expand_variables("{date} {time} {hour24}", &context);
        assert_eq!(expansion.text, "2024-05-06 19:08:09 19");
    }

    #[test]
    fn falls_back_to_file_modified_time_then_now() {
        let modified = ExpansionContext {
            file_modified_time: Some("2023-11-12T01:02:03".to_owned()),
            now: Some(sample_now()),
            ..ExpansionContext::default()
        };
        assert_eq!(expand_variables("{year4}", &modified).text, "2023");
        let only_now = ExpansionContext {
            now: Some(sample_now()),
            ..ExpansionContext::default()
        };
        assert_eq!(expand_variables("{year4}", &only_now).text, "2024");
    }

    #[test]
    fn subsecond_is_empty_without_a_fractional_second() {
        let with_subsecond = ExpansionContext {
            capture_time: Some("2024-05-06T19:08:09.123".to_owned()),
            ..ExpansionContext::default()
        };
        assert_eq!(expand_variables("{subsecond}", &with_subsecond).text, "123");
        let short = ExpansionContext {
            capture_time: Some("2024-05-06T19:08:09.1".to_owned()),
            ..ExpansionContext::default()
        };
        assert_eq!(expand_variables("{subsecond}", &short).text, "100");
        let without = ExpansionContext {
            capture_time: Some("2024-05-06T19:08:09".to_owned()),
            ..ExpansionContext::default()
        };
        assert_eq!(expand_variables("{subsecond}", &without).text, "");
    }

    #[test]
    fn leaves_unknown_variables_verbatim_and_reports_them() {
        let expansion = expand_variables("{nope} {also-nope} {city}", &ExpansionContext::default());
        assert_eq!(expansion.text, "{nope} {also-nope} ");
        assert_eq!(expansion.unknown_variables, ["nope", "also-nope"]);
    }

    #[test]
    fn reports_sequence_variables_when_no_sequence_is_available() {
        let expansion = expand_variables("{seq:4} {seqn}", &ExpansionContext::default());
        assert_eq!(expansion.text, "{seq:4} {seqn}");
        assert_eq!(expansion.unknown_variables, ["seq:4", "seqn"]);
    }

    #[test]
    fn an_out_of_range_sequence_width_is_unknown() {
        let context = ExpansionContext {
            sequence: Some(7),
            ..ExpansionContext::default()
        };
        assert_eq!(expand_variables("{seq:0}", &context).text, "{seq:0}");
        assert_eq!(expand_variables("{seq:21}", &context).text, "{seq:21}");
    }

    #[test]
    fn a_brace_or_newline_inside_a_token_leaves_the_outer_token_verbatim() {
        let context = sample_context();
        let expansion = expand_variables("{city{city}} {city\n}", &context);
        assert_eq!(expansion.text, "{cityGöteborg} {city\n}");
        assert!(expansion.unknown_variables.is_empty());
    }

    #[test]
    fn date_patterns_use_photomechanic_tokens_and_strftime() {
        let context = ExpansionContext {
            capture_time: Some("2024-05-06T19:08:09".to_owned()),
            ..ExpansionContext::default()
        };
        assert_eq!(
            expand_variables("{date:YYYY/MM/DD}", &context).text,
            "2024/05/06"
        );
        assert_eq!(
            expand_variables("{date:%Y-%m-%d}", &context).text,
            "2024-05-06"
        );
        assert_eq!(
            expand_variables("{date:%Y-%m-%d %H:%M:%S}", &context).text,
            "2024-05-06 19:08:09"
        );
        assert_eq!(expand_variables("{date:}", &context).text, "2024-05-06");
        assert_eq!(
            expand_variables("{date:YYYY at HHmm}", &context).text,
            "2024 at 1908"
        );
    }

    #[test]
    fn date_patterns_needing_a_timezone_or_invalid_are_left_unexpanded_and_reported() {
        let context = ExpansionContext {
            capture_time: Some("2024-05-06T19:08:09".to_owned()),
            ..ExpansionContext::default()
        };
        for token in [
            "{date:%z}",
            "{date:%Z}",
            "{date:%:z}",
            "{date:%#z}",
            "{date:%Q}",
            "{date:%}",
            "{date:%Y-%m-%d %z}",
        ] {
            let expansion = expand_variables(token, &context);
            assert_eq!(expansion.text, token);
            assert_eq!(
                expansion.unknown_variables,
                [token.trim_matches(['{', '}'])]
            );
            assert!(expansion.edits.is_empty());
        }
    }

    #[test]
    fn a_bad_date_pattern_does_not_stop_other_variables_from_expanding() {
        let expansion = expand_variables("{date:%z} {city}", &sample_context());
        assert_eq!(expansion.text, "{date:%z} Göteborg");
    }

    #[test]
    fn edits_are_reported_in_input_and_output_coordinates() {
        let context = sample_context();
        let expansion = expand_variables("a{city}b", &context);
        assert_eq!(expansion.text, "aGöteborgb");
        assert_eq!(expansion.edits.len(), 1);
        let edit = expansion.edits[0];
        assert_eq!((edit.from, edit.to), (1, 7));
        assert_eq!((edit.new_from, edit.new_to), (1, 1 + "Göteborg".len()));
    }

    #[test]
    fn a_slice_counts_characters_and_stops_at_the_end_of_the_value() {
        let context = sample_context();
        for (token, expected) in [
            ("{city:0,3}", "Göt"),
            ("{ CITY : 1 , 2 }", "öt"),
            ("{city:6,100}", "rg"),
            ("{city:100,1}", ""),
            ("{city:1,18446744073709551615}", "öteborg"),
            ("{city:18446744073709551615,1}", ""),
            ("{fbas:0,3}", "ABC"),
            ("{seq:0,1}", "7"),
            ("{seq:3}", "007"),
        ] {
            let expansion = expand_variables(token, &context);
            assert_eq!(expansion.text, expected, "{token}");
        }
        for token in ["{city:-1,2}", "{city:1}", "{nosuch:0,1}"] {
            assert_eq!(expand_variables(token, &context).text, token);
        }
    }

    #[test]
    fn a_known_variable_without_data_expands_to_the_empty_string() {
        let expansion = expand_variables("[{city}]", &ExpansionContext::default());
        assert_eq!(expansion.text, "[]");
        assert!(expansion.unknown_variables.is_empty());
    }
}
