use std::fmt::Write;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use chrono::format::{Item, StrftimeItems};
use photorig_core::{CameraInfo, ShootingData};

const DEFAULT_FOLDER_DATE_FORMAT: &str = "%Y-%m-%d";
const DEFAULT_SEQUENCE_WIDTH: usize = 4;
const MAX_SEQUENCE_WIDTH: usize = 12;
const UNKNOWN_VALUE: &str = "unknown";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("unknown variable {{{0}}}")]
    UnknownVariable(String),
    #[error("unclosed variable in {0:?}")]
    Unclosed(String),
    #[error("invalid date format {0:?}")]
    InvalidDateFormat(String),
    #[error("invalid sequence width {0:?}")]
    InvalidSequenceWidth(String),
    #[error("{0:?} leaves the destination folder")]
    LeavesDestination(String),
    #[error("a file name template cannot contain folders: {0:?}")]
    FolderInFileName(String),
    #[error("the file name template is empty")]
    EmptyFileName,
}

/// What `[name]` in a folder or file name pattern stands for. `None` leaves it as typed.
pub type NameCodes<'codes> = dyn Fn(&str, &NamedFile) -> Option<String> + Send + Sync + 'codes;

/// What is known about a file on a card while it is being named.
pub struct NamedFile<'a> {
    pub path_on_card: &'a Path,
    pub captured: NaiveDateTime,
    pub camera: Option<&'a CameraInfo>,
    pub shooting: Option<&'a ShootingData>,
    pub sequence_number: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Text(String),
    CaptureDate(String),
    Camera,
    Card,
    Sequence(usize),
    FileName,
    HotCode(String),
    Slice(Box<Segment>, usize, usize),
}

impl Segment {
    fn append_to(&self, expanded: &mut String, values: &NameValues) {
        match self {
            Segment::Text(text) => expanded.push_str(text),
            Segment::CaptureDate(format) => {
                write!(expanded, "{}", values.captured.format(format))
                    .expect("date formats are validated when the template is parsed");
            }
            Segment::Camera => {
                expanded.push_str(&as_name_part(values.camera.unwrap_or(UNKNOWN_VALUE)))
            }
            Segment::Card => expanded.push_str(&as_name_part(values.card)),
            Segment::Sequence(width) => {
                expanded.push_str(&format!("{:0width$}", values.sequence_number));
            }
            Segment::FileName => expanded.push_str(&as_name_part(values.original_stem)),
            Segment::HotCode(name) => match (values.hot_code)(name) {
                Some(value) => expanded.push_str(&as_name_part(&value)),
                None => {
                    expanded.push('[');
                    expanded.push_str(name);
                    expanded.push(']');
                }
            },
            Segment::Slice(whole, start, length) => {
                let mut value = String::new();
                whole.append_to(&mut value, values);
                expanded.extend(value.chars().skip(*start).take(*length));
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NameTemplate(Vec<Segment>);

#[derive(Clone, Copy)]
pub(crate) struct NameValues<'a> {
    pub(crate) captured: NaiveDateTime,
    pub(crate) camera: Option<&'a str>,
    pub(crate) card: &'a str,
    pub(crate) sequence_number: u32,
    pub(crate) original_stem: &'a str,
    pub(crate) hot_code: &'a dyn Fn(&str) -> Option<String>,
}

impl NameTemplate {
    fn parse(template: &str) -> Result<Self, TemplateError> {
        let mut segments = Vec::new();
        let mut rest = template;
        while let Some(opening) = rest.find(['{', '[']) {
            let (text, from_opening) = rest.split_at(opening);
            segments.push(Segment::Text(text.to_owned()));
            if let Some(after_brace) = from_opening.strip_prefix('{') {
                let Some((variable, after_variable)) = after_brace.split_once('}') else {
                    return Err(TemplateError::Unclosed(template.to_owned()));
                };
                segments.push(parse_variable(variable)?);
                rest = after_variable;
            } else if let Some((name, after_name)) = bracketed_name(&from_opening[1..]) {
                segments.push(Segment::HotCode(name.to_owned()));
                rest = after_name;
            } else {
                segments.push(Segment::Text("[".to_owned()));
                rest = &from_opening[1..];
            }
        }
        segments.push(Segment::Text(rest.to_owned()));
        segments.retain(|segment| *segment != Segment::Text(String::new()));
        Ok(Self(segments))
    }

    fn expand(&self, values: &NameValues) -> String {
        let mut expanded = String::new();
        for segment in &self.0 {
            segment.append_to(&mut expanded, values);
        }
        expanded
    }

    fn literal_text(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|segment| match segment {
            Segment::Text(text) | Segment::CaptureDate(text) => Some(text.as_str()),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    folder: Option<NameTemplate>,
    file_name: Option<NameTemplate>,
}

impl Default for Layout {
    fn default() -> Self {
        Self::keeping_camera_names("")
            .expect("the default layout keeps camera names in the destination itself")
    }
}

impl Layout {
    pub fn new(folder_template: &str, file_name_template: &str) -> Result<Self, TemplateError> {
        let folder = NameTemplate::parse(folder_template)?;
        let file_name = NameTemplate::parse(file_name_template)?;
        if leaves_destination(folder_template) {
            return Err(TemplateError::LeavesDestination(folder_template.to_owned()));
        }
        if file_name
            .literal_text()
            .any(|text| text.contains(['/', '\\']))
        {
            return Err(TemplateError::FolderInFileName(
                file_name_template.to_owned(),
            ));
        }
        if file_name.0.is_empty() {
            return Err(TemplateError::EmptyFileName);
        }
        Ok(Self {
            folder: Some(folder),
            file_name: Some(file_name),
        })
    }

    pub fn keeping_camera_names(folder_template: &str) -> Result<Self, TemplateError> {
        let folder = NameTemplate::parse(folder_template)?;
        if leaves_destination(folder_template) {
            return Err(TemplateError::LeavesDestination(folder_template.to_owned()));
        }
        Ok(Self {
            folder: Some(folder),
            file_name: None,
        })
    }

    pub fn renames_files(&self) -> bool {
        self.file_name.is_some()
    }

    pub(crate) fn relative_folder(&self, values: &NameValues) -> PathBuf {
        self.folder.as_ref().map_or_else(PathBuf::new, |template| {
            template
                .expand(values)
                .split(['/', '\\'])
                .map(without_trailing_dots_and_spaces)
                .filter(|part| !part.is_empty())
                .collect()
        })
    }

    pub(crate) fn file_stem(&self, values: &NameValues, original_stem: &str) -> String {
        let Some(template) = &self.file_name else {
            return original_stem.to_owned();
        };
        let expanded = as_name_part(&template.expand(values));
        match without_trailing_dots_and_spaces(&expanded) {
            "" => UNKNOWN_VALUE.to_owned(),
            stem => stem.to_owned(),
        }
    }
}

// Brackets around a separator or a variable stay text.
fn bracketed_name(after_bracket: &str) -> Option<(&str, &str)> {
    let (name, after_name) = after_bracket.split_once(']')?;
    (!name.contains(['[', '{', '/', '\\'])).then_some((name, after_name))
}

// `{variable:start,length}`. A date's argument is its format, commas and all.
fn character_slice(variable: &str) -> Option<(&str, usize, usize)> {
    let (name, slice) = variable.split_once(':')?;
    let (start, length) = slice.split_once(',')?;
    (name != "date").then_some(())?;
    Some((
        name,
        start.trim().parse().ok()?,
        length.trim().parse().ok()?,
    ))
}

fn parse_variable(variable: &str) -> Result<Segment, TemplateError> {
    if let Some((name, start, length)) = character_slice(variable) {
        let whole = parse_variable(name)?;
        return Ok(Segment::Slice(Box::new(whole), start, length));
    }
    let (name, argument) = match variable.split_once(':') {
        Some((name, argument)) => (name, Some(argument)),
        None => (variable, None),
    };
    match (name, argument) {
        ("date", format) => parse_date_format(format.unwrap_or(DEFAULT_FOLDER_DATE_FORMAT)),
        ("seq", None) => Ok(Segment::Sequence(DEFAULT_SEQUENCE_WIDTH)),
        ("seq", Some(width)) => parse_sequence_width(width),
        ("camera", None) => Ok(Segment::Camera),
        ("card", None) => Ok(Segment::Card),
        ("filename", None) => Ok(Segment::FileName),
        _ => Err(TemplateError::UnknownVariable(variable.to_owned())),
    }
}

fn parse_date_format(format: &str) -> Result<Segment, TemplateError> {
    let sample = NaiveDateTime::default();
    let is_formattable = !StrftimeItems::new(format).any(|item| item == Item::Error)
        && write!(String::new(), "{}", sample.format(format)).is_ok();
    is_formattable
        .then(|| Segment::CaptureDate(format.to_owned()))
        .ok_or_else(|| TemplateError::InvalidDateFormat(format.to_owned()))
}

fn parse_sequence_width(width: &str) -> Result<Segment, TemplateError> {
    width
        .parse()
        .ok()
        .filter(|width| *width <= MAX_SEQUENCE_WIDTH)
        .map(Segment::Sequence)
        .ok_or_else(|| TemplateError::InvalidSequenceWidth(width.to_owned()))
}

fn leaves_destination(folder_template: &str) -> bool {
    folder_template.starts_with(['/', '\\'])
        || folder_template.contains(':') && folder_template.chars().nth(1) == Some(':')
        || folder_template.split(['/', '\\']).any(|part| part == "..")
}

fn as_name_part(value: &str) -> String {
    value
        .chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            character if character.is_control() => '_',
            character => character,
        })
        .collect()
}

fn without_trailing_dots_and_spaces(part: &str) -> &str {
    // Windows silently drops these, which would make two names one; it also covers ".." parts.
    part.trim().trim_end_matches(['.', ' '])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values<'a>() -> NameValues<'a> {
        NameValues {
            captured: chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
                .unwrap()
                .and_hms_opt(14, 5, 9)
                .unwrap(),
            camera: Some("NIKON Z 6"),
            card: "XQD/1",
            sequence_number: 7,
            original_stem: "_DSC0001",
            hot_code: &|name| match name {
                "who" => Some("AC/DC".to_owned()),
                "up" => Some("..".to_owned()),
                _ => None,
            },
        }
    }

    #[test]
    fn expands_every_variable() {
        let layout = Layout::new(
            "{date:%Y}/{date}/{camera}",
            "{date:%Y%m%d}_{card}_{seq}_{seq:6}_{filename}",
        )
        .unwrap();

        assert_eq!(
            layout.relative_folder(&values()),
            PathBuf::from("2026/2026-12-01/NIKON Z 6")
        );
        assert_eq!(
            layout.file_stem(&values(), "_DSC0001"),
            "20261201_XQD_1_0007_000007__DSC0001"
        );
    }

    #[test]
    fn a_layout_that_keeps_camera_names_renames_nothing() {
        let layout = Layout::keeping_camera_names("{date}").unwrap();

        assert_eq!(
            layout.relative_folder(&values()),
            PathBuf::from("2026-12-01")
        );
        assert_eq!(layout.file_stem(&values(), "_DSC0001"), "_DSC0001");
        assert_eq!(
            Layout::keeping_camera_names("")
                .unwrap()
                .relative_folder(&values()),
            PathBuf::new()
        );
    }

    #[test]
    fn refuses_templates_that_could_write_elsewhere() {
        assert!(matches!(
            Layout::new("../{date}", "{filename}"),
            Err(TemplateError::LeavesDestination(_))
        ));
        assert!(matches!(
            Layout::new("/photos", "{filename}"),
            Err(TemplateError::LeavesDestination(_))
        ));
        assert!(matches!(
            Layout::new("", "a/{filename}"),
            Err(TemplateError::FolderInFileName(_))
        ));
    }

    #[test]
    fn refuses_unknown_variables_and_date_formats() {
        assert!(matches!(
            NameTemplate::parse("{nope}"),
            Err(TemplateError::UnknownVariable(_))
        ));
        assert!(matches!(
            NameTemplate::parse("{date:%Q}"),
            Err(TemplateError::InvalidDateFormat(_))
        ));
        assert!(matches!(
            NameTemplate::parse("{date:%z}"),
            Err(TemplateError::InvalidDateFormat(_))
        ));
    }

    #[test]
    fn only_a_typed_separator_makes_a_folder_of_a_hot_codes_value() {
        let layout = Layout::new("[who]/[up]/[sic]/{date}", "[up]").unwrap();

        assert_eq!(
            layout.relative_folder(&values()),
            PathBuf::from("AC_DC/[sic]/2026-12-01")
        );
        assert_eq!(layout.file_stem(&values(), "_DSC0001"), UNKNOWN_VALUE);
    }

    #[test]
    fn a_slice_counts_the_characters_of_a_variable() {
        let layout = Layout::new("{camera:0,5}", "{filename:1,100}_{seq:9,1}").unwrap();

        assert_eq!(layout.relative_folder(&values()), PathBuf::from("NIKON"));
        assert_eq!(layout.file_stem(&values(), "_DSC0001"), "DSC0001_");
    }

    #[test]
    fn a_value_never_adds_a_folder_level() {
        let layout = Layout::new("{card}", "{filename}").unwrap();

        assert_eq!(layout.relative_folder(&values()), PathBuf::from("XQD_1"));
    }
}
